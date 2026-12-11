# Spec Delta

## ADDED Requirements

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
