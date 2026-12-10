## ADDED Requirements

### Requirement: Panel colour correction
The system SHALL boost the saturation of the pixels it sends to the screen, so colours such as the Claude accent look on the panel as saturated as in the rendered screenshots. The correction SHALL apply only to the pixels sent to the device; rendered images and screenshots SHALL stay unchanged. A neutral setting SHALL send the rendered values unchanged.

#### Scenario: Accent colour on the panel
- **WHEN** the dashboard is shown with `panel_saturation` set to the factor picked for this panel
- **THEN** the mascot and "CLAUDE" wordmark on the panel look as saturated as in `turzx-claude render --demo` output viewed on a monitor

#### Scenario: Greys are preserved
- **WHEN** a pixel is grey, black or white
- **THEN** the value sent to the screen is the same as without correction

#### Scenario: Neutral setting
- **WHEN** the config sets `panel_saturation = 1.0`
- **THEN** every pixel is sent as the plain RGB565 truncation of the rendered colour

#### Scenario: Screenshots unaffected
- **WHEN** a screenshot is rendered with any `panel_saturation`
- **THEN** it is identical to the one rendered with the neutral setting

## MODIFIED Requirements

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
