# activity-display Specification

## Purpose

Shows the Claude activity model on the Turing UsbMonitor 3.5" IPS screen as a glanceable dashboard. A blinking alert draws the user's eye when a session needs input.

## Requirements

### Requirement: Device connection
The system SHALL connect to the screen through a configured serial port, or auto-detect it (default: the device with serial number `USB35INCHIPSV2` / USB id `1a86:5722`). It SHALL drive the screen in landscape orientation at 480×320.

#### Scenario: Auto-detect
- **WHEN** the daemon starts with no port configured and the screen is plugged in
- **THEN** it opens the screen and draws the dashboard within 5 seconds

#### Scenario: Permission denied on port
- **WHEN** the serial port exists but cannot be opened due to permissions
- **THEN** the daemon logs an actionable error naming the `dialout` group or udev rule and retries periodically instead of exiting

### Requirement: Reconnect after unplug
The system SHALL survive the screen being unplugged or the serial link failing. It SHALL retry the connection every few seconds and fully redraw once the screen is back.

#### Scenario: Replug
- **WHEN** the screen is unplugged for 30 seconds and plugged back in
- **THEN** the dashboard reappears within 10 seconds without restarting the daemon

### Requirement: Dashboard layout
While at least one live session exists, or a session ended within the idle timeout, the system SHALL show:
- a header with the current time and counters of working / needs-attention sessions
- one card per live session, sorted attention first
- a recent-sessions strip
- a footer with today's tokens, cost and lines changed

When plan-limit usage is available, the footer SHALL show it instead and today's totals move into the recent-sessions strip (see Plan usage).

#### Scenario: Three live sessions
- **WHEN** there are 3 live sessions (1 needs permission, 2 working)
- **THEN** the needs-permission card is first, each card shows title, project, state label and colour, and elapsed time, and the header shows "2 working · 1 waiting"

#### Scenario: More sessions than fit
- **WHEN** there are more live sessions than card slots
- **THEN** attention sessions are always shown, and the remaining slot shows "+N more"

### Requirement: State colour coding
Each session state SHALL have a distinct colour and a text label, so state is readable without relying on colour alone: working = blue "WORKING", needs-permission = red "PERMISSION", waiting-input = amber "YOUR TURN", idle = grey "IDLE".

#### Scenario: Waiting session label
- **WHEN** a session is `waiting-input`
- **THEN** its card shows the amber accent and the text "YOUR TURN" with the time waited

### Requirement: Attention highlight
A session that needs attention SHALL get a coloured border on its card within 2 seconds. The border SHALL stay steady (not blinking) while blinking is suppressed by user input.

#### Scenario: Highlight while typing
- **WHEN** a session enters `waiting-input` while the user is typing
- **THEN** its card shows a steady amber border and the screen does not pulse

### Requirement: Attention blinking
When a session needs attention, the system SHALL blink: brightness pulses about once per second, and the outer frame and card border toggle with it. Blinking SHALL stop within 2 seconds after no session needs attention.

#### Scenario: Blink starts and stops on answer
- **WHEN** a session enters `needs-permission` and the user has not touched keyboard or mouse since
- **THEN** the screen starts blinking within 2 seconds
- **AND WHEN** the user approves the prompt and the session returns to `working`
- **THEN** blinking stops and brightness returns to the normal level

#### Scenario: Blink fatigue limit
- **WHEN** a session has needed attention for longer than the configured blink limit (default 10 minutes)
- **THEN** the screen stops pulsing brightness but keeps the attention card highlighted

### Requirement: Blinking yields to user input
Where the OS reports keyboard/mouse activity (Wayland `ext-idle-notify-v1`, macOS `HIDIdleTime`), the system SHALL stop blinking within 1 second of any input after the session started waiting, and SHALL resume after the configured resume delay (default 60 seconds) without input while the session still waits. Only input timestamps are used, never key contents. Without such a source the screen blinks until attention ends.

#### Scenario: Typing stops blinking
- **WHEN** the screen is blinking and the user presses a key
- **THEN** blinking stops within 1 second and the card keeps a steady highlight
- **AND WHEN** the user then stays away for 60 seconds without answering
- **THEN** blinking resumes

#### Scenario: Desktop session starts after the daemon
- **GIVEN** the daemon started at boot before the Wayland compositor was running, and its environment has no `WAYLAND_DISPLAY`
- **WHEN** the compositor comes up and the user logs in
- **THEN** within 30 seconds of the compositor socket appearing, typing stops blinking, with no daemon restart

#### Scenario: Compositor restarts
- **WHEN** the Wayland compositor restarts while the daemon runs
- **THEN** within 30 seconds of the new compositor accepting connections, typing stops blinking again

### Requirement: Plan usage
For subscription plans, the system SHALL show the usage of the rolling 5-hour session window prominently (large percentage, wide bar, time to reset) and the weekly window smaller, coloured green below 50 %, amber below 80 % and red above. A window whose reset time has passed SHALL show 0 %.

#### Scenario: Session window dominates
- **WHEN** the status line last reported 5-hour usage 42 % resetting in 2 h 10 m and weekly usage 18 %
- **THEN** the footer shows "42%" large with a green bar and "resets 2h 10m", and "WEEK 18%" with a thin bar

#### Scenario: Window rolled over
- **WHEN** the 5-hour window's reset time passes before the next status line refresh
- **THEN** the session usage shows 0 %

### Requirement: Plan usage capture
The system SHALL read plan usage from the `rate_limits` object Claude Code passes to the status line, through a wrapper around the user's status line command that leaves its output unchanged. Without data the footer shows today's totals.

#### Scenario: Status line output unchanged
- **WHEN** the status line command is wrapped
- **THEN** Claude Code shows exactly the same status line as before

### Requirement: Idle mode
When no live session exists and no session ended within the idle timeout (default 15 minutes), the system SHALL switch to a dimmed idle screen showing the clock, today's totals and the last session. Any new session or attention event SHALL restore the dashboard and normal brightness.

#### Scenario: Enter idle
- **WHEN** the last session ended 15 minutes ago and no session is live
- **THEN** the screen shows the idle view at reduced brightness

#### Scenario: Wake on new session
- **WHEN** a new Claude Code session starts while idle
- **THEN** the dashboard is shown at normal brightness within 3 seconds

### Requirement: Refresh behavior
The system SHALL refresh live values (clock, elapsed times, states) at least every 2 seconds. It SHALL update only the screen regions that changed, so the serial link can keep up.

#### Scenario: Only clock changes
- **WHEN** nothing but the clock changed since the last frame
- **THEN** only the header region is sent to the screen

### Requirement: Configurable behavior
The system SHALL read an optional user configuration file covering:
- serial port
- normal, dim and blink brightness
- screen orientation (normal or rotated 180°)
- panel colour correction (`panel_saturation`)
- idle timeout, blink resume delay and blink limit
- idle threshold for sessions
- maximum recent sessions
- whether to show cost

Missing keys SHALL use defaults.

#### Scenario: Hide cost
- **WHEN** the config sets cost display off
- **THEN** no USD amounts appear on any screen

### Requirement: Clean shutdown
On stop, the system SHALL clear the screen or turn it off, so it does not keep showing stale state.

#### Scenario: Service stopped
- **WHEN** the daemon receives SIGTERM
- **THEN** the screen is turned off before the process exits

### Requirement: Update latency
A hook event SHALL start reaching the screen within 100 ms. A change confined to one session card SHALL be fully on screen within 300 ms. If the state changes again while an earlier update is still being sent, the system SHALL stop sending the outdated frame and send the newest one instead.

#### Scenario: Permission prompt appears quickly
- **WHEN** a working session raises a permission prompt and its card stays in the same slot
- **THEN** the first changed pixels are sent within 100 ms of the hook event
- **AND** the card shows "PERMISSION" within 300 ms of the hook event

#### Scenario: Newer state preempts an older update
- **WHEN** a large update (for example, cards reordering) is being sent and the user answers the prompt before it finishes
- **THEN** the system stops sending the outdated frame within one band (about 50 ms of link time) and sends what differs between the panel's actual contents and the newest frame
- **AND** the panel ends up showing the newest frame exactly

#### Scenario: Swapped cards repaint only their content
- **WHEN** two session cards swap slots and nothing else changes
- **THEN** only the regions around the accent bars, pills, texts and borders that differ are sent; rows that hold only card background are not resent

### Requirement: Remote Control indicator
A live session under Claude Code Remote Control SHALL show a remote icon before its title on its card or compact row. The icon SHALL appear within 2 seconds after Remote Control connects and disappear within 2 seconds after it disconnects. It SHALL also show in privacy mode, because it reveals no text.

#### Scenario: Remote session card
- **WHEN** a live session is under Remote Control
- **THEN** its card shows the remote icon left of the title, and the title is truncated to make room for it

#### Scenario: Local session card
- **WHEN** a live session has never connected to Remote Control
- **THEN** its card shows no remote icon and its title starts at the usual position

#### Scenario: Remote Control turned off
- **WHEN** the user disconnects Remote Control in a session
- **THEN** the remote icon disappears from that session's card within 2 seconds

### Requirement: Panel colour correction
The system SHALL boost the saturation of the pixels it sends to the screen, so colours such as the Claude accent look on the panel as saturated as in the rendered screenshots. The correction SHALL apply only to the pixels sent to the device; rendered images and screenshots SHALL stay unchanged. A neutral setting SHALL send the rendered values unchanged.

#### Scenario: Accent colour on the panel
- **WHEN** the dashboard is shown with `panel_saturation` set to the factor picked for this panel
- **THEN** the mascot and "CLAUDE" wordmark on the panel look as saturated as in `claude-turzx render --demo` output viewed on a monitor

#### Scenario: Greys are preserved
- **WHEN** a pixel is grey, black or white
- **THEN** the value sent to the screen is the same as without correction

#### Scenario: Neutral setting
- **WHEN** the config sets `panel_saturation = 1.0`
- **THEN** every pixel is sent as the plain RGB565 truncation of the rendered colour

#### Scenario: Screenshots unaffected
- **WHEN** a screenshot is rendered with any `panel_saturation`
- **THEN** it is identical to the one rendered with the neutral setting

### Requirement: Screen off during system sleep
Before the computer suspends or hibernates, the system SHALL turn the screen off, so it does not keep showing a stale frame with the backlight on while the computer sleeps. Until resume it SHALL neither draw nor reconnect. Where the OS sleep notification is unavailable, the daemon SHALL log this once and keep running.

#### Scenario: Suspend while a session needs attention
- **WHEN** the computer suspends while the screen is blinking for a session that needs permission
- **THEN** the screen is turned off before the computer sleeps

#### Scenario: No sleep notification available
- **WHEN** the daemon starts on a system without the OS sleep notification
- **THEN** it logs once that sleep handling is unavailable and shows the dashboard as usual

### Requirement: Redraw after resume
After the computer resumes from sleep, the system SHALL reconnect to the screen if needed and fully redraw the current state at the brightness that state calls for. This SHALL also happen when no sleep notification was received but the daemon detects that it was paused for much longer than its refresh interval.

#### Scenario: Resume
- **WHEN** the computer resumes from suspend with the screen still plugged in
- **THEN** the screen shows the current dashboard (or idle screen) within 10 seconds, without restarting the daemon

#### Scenario: Resume without a sleep notification
- **WHEN** the daemon was paused by a sleep it was not notified about and the screen link survived
- **THEN** the next refresh after resume redraws the whole screen instead of only the changed regions

### Requirement: Experiment tag
A live session card SHALL show an "EXP" tag on its meta line while the session is in an experiment. Compact rows SHALL NOT show it. The tag SHALL appear within 2 seconds after the transcript records the enrolment and disappear within 2 seconds after it is cleared. It SHALL also show in privacy mode, because it reveals no text.

#### Scenario: Card of a session in an experiment
- **WHEN** a live session is in an experiment and is shown as a card
- **THEN** its meta line ends with the "EXP" tag after the model and any detail

#### Scenario: Card of a session not in an experiment
- **WHEN** a live session is not in an experiment
- **THEN** its meta line shows no "EXP" tag

#### Scenario: Experiment cleared
- **WHEN** a session's experiment flag is cleared
- **THEN** the "EXP" tag disappears from its card within 2 seconds

### Requirement: Model mismatch warning
A live session with a model mismatch SHALL show a warning in the alert colour. On a card, the model on the meta line SHALL show the served model with a warning mark, in the alert colour. On a compact row, a warning mark SHALL show before the title, and the title SHALL be truncated to make room. The warning SHALL appear and disappear within 2 seconds of the mismatch starting or ending, and SHALL also show in privacy mode.

#### Scenario: Card with a model mismatch
- **WHEN** a session selected Opus but its newest reply came from Sonnet, and it is shown as a card
- **THEN** its meta line shows the served model, Sonnet, with a warning mark in the alert colour

#### Scenario: Compact row with a model mismatch
- **WHEN** a session with a model mismatch is shown as a compact row
- **THEN** a warning mark in the alert colour shows left of the title, and the title is truncated to make room

#### Scenario: Mismatch ends
- **WHEN** the session's next reply comes from the selected model
- **THEN** the warning disappears within 2 seconds and the model shows in its usual colour

#### Scenario: Only changed regions are sent
- **WHEN** only a session's experiment flag or mismatch changes
- **THEN** only the regions of that card's meta line or that row's title that differ are sent to the screen
