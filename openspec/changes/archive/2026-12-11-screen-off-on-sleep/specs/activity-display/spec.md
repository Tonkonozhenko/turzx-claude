# Spec Delta

## ADDED Requirements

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
