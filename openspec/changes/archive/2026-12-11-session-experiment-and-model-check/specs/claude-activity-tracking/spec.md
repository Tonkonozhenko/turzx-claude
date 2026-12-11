# Spec Delta

## ADDED Requirements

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
