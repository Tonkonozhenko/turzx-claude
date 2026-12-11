# claude-activity-tracking Specification

## Purpose

Builds a live picture of Claude Code activity on the local machine: which sessions are running, what each one is doing, which ones need the user's attention, and how much work was done today. The display uses this picture as its single source of truth.

## Requirements

### Requirement: Discover live sessions
The system SHALL treat every Claude Code session registered in the local session registry, whose owning process is still alive, as a live session. For each one it SHALL expose the session id, display name, working directory (shown as a project name), start time and last update time.

#### Scenario: Running session is listed
- **WHEN** a Claude Code session is running in `/home/alex/projects/claude-turzx`
- **THEN** the activity model contains a live session whose project is `claude-turzx` and whose start time matches the session's start

#### Scenario: Stale registry entry is ignored
- **WHEN** a registry entry exists but its process id is no longer running
- **THEN** the session is not shown as live and is moved to recent history

### Requirement: Derive session state
The system SHALL classify each live session into exactly one state: `working`, `needs-permission`, `waiting-input`, or `idle`. Hook events take precedence over the registry status if they are newer than it.

#### Scenario: Busy session
- **WHEN** the registry reports a session as `busy` and no newer attention event exists
- **THEN** its state is `working`

#### Scenario: Permission prompt
- **WHEN** a notification event of type permission prompt is received for a session
- **THEN** its state becomes `needs-permission` within 2 seconds

#### Scenario: Turn finished
- **WHEN** a session finishes its turn (stop event) or reports an idle prompt notification
- **THEN** its state becomes `waiting-input`

#### Scenario: User replies
- **WHEN** the user submits a prompt in a session that was `needs-permission` or `waiting-input`
- **THEN** its state returns to `working` and the attention flag is cleared

#### Scenario: Long-idle session
- **WHEN** a session has been `waiting-input` for longer than the configured idle threshold (default 30 minutes)
- **THEN** its state becomes `idle` and it no longer counts as needing attention

#### Scenario: Question to the user
- **WHEN** a session asks the user a question (a permission request for the `AskUserQuestion` tool, followed by its permission prompt notification)
- **THEN** its state becomes `waiting-input` with the detail "question", not `needs-permission`, and its waiting time counts from the question

#### Scenario: Background task still running
- **WHEN** a session has finished its turn but a background task it started has not yet reported completion (the transcript records the task id and no matching task notification)
- **THEN** its state is `working` with a detail giving the number of running background tasks, and it does not count as needing attention
- **AND** a background task without a completion notification stops counting after 12 hours

### Requirement: Attention flag
The system SHALL mark a session as needing attention while its state is `needs-permission` or `waiting-input`. It SHALL expose the number of sessions needing attention and the time each one has been waiting.

#### Scenario: Two sessions blocked
- **WHEN** one session needs permission and another is waiting for input
- **THEN** the activity model reports 2 sessions needing attention, ordered with `needs-permission` first

### Requirement: Session title and activity details
For each session the system SHALL expose a human-readable title, taken in order of preference from the session's custom name, its AI-generated title, or the project name. It SHALL also expose the time of its last assistant activity.

#### Scenario: AI title available
- **WHEN** the transcript contains an AI-generated title "Checkout API refactor" and the session has no custom name
- **THEN** the session title is "Checkout API refactor"

### Requirement: Recent sessions history
The system SHALL expose the most recently ended sessions (default up to 5, ended within the last 24 hours) with title, project, duration, end time and cost.

#### Scenario: Session ends
- **WHEN** a live session's process exits
- **THEN** it appears at the top of recent history with its duration and cost

### Requirement: Daily usage totals
The system SHALL compute totals for the current local day across all sessions: session count, input and output tokens, cost in USD, and lines added and removed. Totals SHALL include sessions that are still running.

#### Scenario: Totals after a session
- **WHEN** a session today recorded a cost of $0.97 and added 2 lines
- **THEN** today's totals include $0.97 and +2 lines

#### Scenario: Day rollover
- **WHEN** the local date changes
- **THEN** totals reset to cover only the new day's activity

### Requirement: Read-only, local-only data access
The system SHALL NOT modify Claude Code's session registry or transcripts, and SHALL NOT send any activity data off the machine. Transcript message content (prompts, responses, tool inputs) SHALL NOT be shown or stored. Titles, names and numeric metadata are the only allowed outputs.

#### Scenario: Transcript privacy
- **WHEN** a transcript contains user prompts and tool output
- **THEN** none of that text appears on the screen or in the daemon's state or logs

### Requirement: Tolerate unknown or malformed data
The system SHALL skip unparseable registry files, transcript lines and hook events, log them at debug level, and continue. A Claude Code format change SHALL degrade the display to fewer details rather than crash it.

#### Scenario: Corrupt transcript line
- **WHEN** a transcript contains a truncated JSON line being written at the time of reading
- **THEN** that line is ignored and the rest of the session's data is still reported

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

### Requirement: Experiment detection
The system SHALL expose, for each live session, whether Claude Code has enrolled it in a server-side experiment. The latest `atis-latch` record in the session's transcript decides: a non-empty `atis` value means enrolled, an empty value means not enrolled. The `atis` value SHALL NOT be stored, logged or shown; only the flag is kept.

#### Scenario: Session in an experiment
- **WHEN** a live session's transcript contains an `atis-latch` record with a non-empty `atis`
- **THEN** the activity model marks the session as in an experiment

#### Scenario: Experiment cleared
- **WHEN** a later `atis-latch` record in the same transcript has an empty `atis`
- **THEN** the session is no longer marked as in an experiment

#### Scenario: No experiment records
- **WHEN** a session's transcript has no `atis-latch` record
- **THEN** the session is not marked as in an experiment

#### Scenario: Experiment id stays private
- **WHEN** a session is in an experiment
- **THEN** its `atis` value appears nowhere in the daemon's state, logs, state files or screen

### Requirement: Selected model recording
The status line wrapper SHALL record, for each session, the model id the status line input reports as selected and the time the selection was first seen. It SHALL record nothing else from that input for this purpose. Recording failures SHALL NOT affect the status line output or exit status.

#### Scenario: Model selected
- **WHEN** the status line runs with input for session `s1` whose model id is `claude-opus-5-5`
- **THEN** the recorded selected model for `s1` is `claude-opus-5-5`

#### Scenario: Unchanged selection keeps its time
- **WHEN** the status line runs again for `s1` with the same model id
- **THEN** the recorded selection time stays the time it was first seen

#### Scenario: Model switched
- **WHEN** the status line runs for `s1` with model id `claude-sonnet-5-5` after reporting `claude-opus-5-5`
- **THEN** the recorded selected model for `s1` becomes `claude-sonnet-5-5` with the current time

### Requirement: Model mismatch detection
The system SHALL mark a live session as having a model mismatch when its newest main-thread assistant reply that is newer than the recorded selection names a different model than the selected one. Model ids SHALL be compared without bracketed suffixes such as `[1m]`. Replies from subagents and replies whose model is `<synthetic>` SHALL be ignored. Without a recorded selection, the session SHALL NOT be marked.

#### Scenario: Served model differs
- **WHEN** session `s1` has selected model `claude-opus-5-5` and its newest assistant reply after that selection names `claude-sonnet-5-5`
- **THEN** the activity model marks `s1` as having a model mismatch and reports the served model

#### Scenario: Served model matches
- **WHEN** the selected model is `claude-opus-5-5[1m]` and the newest reply names `claude-opus-5-5`
- **THEN** the session is not marked as having a model mismatch

#### Scenario: Reply from before a model switch
- **WHEN** the user switches from `claude-opus-5-5` to `claude-sonnet-5-5` and the newest reply was sent before the switch by `claude-opus-5-5`
- **THEN** the session is not marked as having a model mismatch

#### Scenario: Synthetic reply
- **WHEN** the newest reply's model is `<synthetic>` and the reply before it matches the selected model
- **THEN** the session is not marked as having a model mismatch

#### Scenario: No status line wrapper
- **WHEN** no selected model has been recorded for a session
- **THEN** the session is not marked as having a model mismatch
