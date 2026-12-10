## ADDED Requirements

### Requirement: Remote Control detection
The system SHALL expose, for each live session, whether Claude Code Remote Control is connected to it. The latest Remote Control record in the session's transcript decides: a non-empty bridge session id means connected, an empty id means disconnected. The bridge session id and owner ids SHALL NOT be stored, logged or shown; only the flag is kept.

#### Scenario: Remote Control connected
- **WHEN** a live session's transcript contains a `bridge-session` record with a non-empty `bridgeSessionId`
- **THEN** the activity model marks the session as remote-controlled

#### Scenario: Remote Control disconnected
- **WHEN** a later `bridge-session` record in the same transcript has an empty `bridgeSessionId`
- **THEN** the session is no longer marked as remote-controlled

#### Scenario: No Remote Control records
- **WHEN** a session's transcript has no `bridge-session` record
- **THEN** the session is not marked as remote-controlled

#### Scenario: Identifiers stay private
- **WHEN** a session is remote-controlled
- **THEN** neither its bridge session id nor its owner account or organization ids appear in the daemon's state, logs or screen
