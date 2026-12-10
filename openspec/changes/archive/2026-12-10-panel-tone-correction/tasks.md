# Tasks

## 1. Colour correction in the `turzx` driver

- [x] 1.1 Add `Tone` (`neutral()`, `saturation(f)`; luma-centred boost in fixed point, clamped) and
  `Canvas::rgb565_le_with(&Tone, Rect)`; keep `rgb565_le` as the neutral case. Verify with unit tests: neutral equals
  today's truncation, greys are unchanged at any factor, and a boost moves `#D97757` away from grey without wrapping
- [x] 1.2 Add `RevA::set_tone` and use the tone in `show_many`. Verify with a fake-transport test that the uploaded
  payload of an accent-coloured rect changes with a boost, and that `rgb565_le` and dirty-rect output are unchanged
- [x] 1.3 Run `pre-commit run --all-files` (clippy, crate graph) and verify it passes

## 2. Calibrate on the device

- [x] 2.1 Add `crates/turzx/examples/tone.rs` (public API only, `[PORT] [--flip]`). It shows labelled columns for
  saturation 1.0/1.2/1.4/1.6/1.8 with the app's accent, model, stat and state colours, the muted grey and a grey
  ramp. Verify it builds with `cargo build --locked -p turzx --example tone`
- [x] 2.2 Ask the user to run `cargo run --locked --release -p turzx --example tone -- --flip` and to pick the
  column matching `docs/screenshots/many.png` on their monitor. Record the result. If 1.0 matches, stop and report. Result: 1.8 was the best of 1.0–1.8; a second run with 1.8–2.6 picked 2.4
- [x] 2.3 Document the example next to `smoke` in README.md ("Commands") and verify the documented command matches
  the one run in 2.2

## 3. Config and daemon

- [x] 3.1 Add `panel_saturation` to `Config` (default 1.0 = off, the user config sets the factor from 2.2; range 0.0–4.0, out of range rejected like
  `brightness`). Verify with config tests: default, parsed value, rejected value
- [x] 3.2 Set the tone on `RevA` when the daemon builds the device (`daemon.rs`, next to the orientation). Verify on
  the device that the mascot and "CLAUDE" wordmark now look like the screenshot, and with `panel_saturation = 1.0`
  look as before
- [x] 3.3 Add `panel_saturation` to the README config example, and add the measured factor to the CLAUDE.md device
  facts. Verify that `cargo test --locked --workspace` passes and that the golden PNGs are unchanged (no
  `UPDATE_GOLDEN`)
- [x] 3.4 Run `pre-commit run --all-files` and verify it passes

## Workflow follow-up

- Archive the change after the user confirms the panel looks right.
