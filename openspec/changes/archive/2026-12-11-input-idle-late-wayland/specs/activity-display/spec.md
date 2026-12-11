# Spec Delta

## MODIFIED Requirements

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
