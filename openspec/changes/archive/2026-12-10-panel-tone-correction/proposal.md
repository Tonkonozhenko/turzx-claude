# Proposal

## Why

The rendered screenshots look right, but on the physical panel the "CLAUDE" wordmark and pixel mascot
(`#D97757`) look washed out, even head-on and at 100 % backlight. The upload path sends the rendered pixels
unchanged (RGB565 truncation costs at most 7/255 per channel). On-device calibration ruled out a tone-curve
cause: lifting mid-tones made the colours look worse. What's left is a panel that shows colour less saturated
than a monitor. Soft colours like the coral lose the most; colours with a channel near full hold up better.

## What Changes

- The `turzx` driver gets an optional saturation boost, applied per pixel when frames are converted to RGB565
  for upload. It pushes each colour away from its own grey; greys, black and white are unchanged. The rendered
  canvas stays untouched, so screenshots and golden PNGs do not change.
- A calibration example shows the app's colours under several saturation factors side by side, so the user can
  pick the factor that matches the screenshots.
- `turzx-claude` gets a `panel_saturation` config key. Its default is `1.0` (off), since the right factor depends on
  the panel; the mounted screen uses 2.4, set in the user config.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `activity-display`: adds a panel colour correction requirement and the `panel_saturation` key to "Configurable
  behavior".

## Impact

- `crates/turzx`: new `tone.rs` (`Tone`), RGB565 conversion (`canvas.rs`), `RevA` (`reva.rs`), new example
  `examples/tone.rs`. This is generic display code with nothing Claude-specific.
- `crates/turzx-claude`: `config.rs`, `daemon.rs` (passes the setting to the driver), README config example.
- No new dependencies. A few integer operations per uploaded pixel; upload time is bound by the 165 KB/s link.
- `CLAUDE.md` device facts gain the measured saturation factor.
