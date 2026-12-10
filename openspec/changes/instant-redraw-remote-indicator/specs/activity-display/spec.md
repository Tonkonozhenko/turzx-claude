## ADDED Requirements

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
