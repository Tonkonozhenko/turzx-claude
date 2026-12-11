# Proposal

## Why

When the PC or laptop suspends, USB ports often stay powered, so the screen keeps its backlight on and keeps showing
the last frame (often a blinking-attention state frozen at full brightness) for the whole night. The daemon handles
SIGTERM, but suspend does not stop the systemd user service, so the "Clean shutdown" path never runs.

## What Changes

- The daemon watches for system sleep on Linux through systemd-logind's `PrepareForSleep` signal on the system D-Bus.
  It holds a logind *delay* inhibitor lock (`what=sleep`, `mode=delay`), so it has time to act before the machine
  actually sleeps.
- Before sleep, the daemon turns the screen off (`ScreenOff`), closes the port, and releases the lock. It stops
  drawing and reconnecting until resume.
- On resume (`PrepareForSleep(false)`) it takes a new lock and reconnects at once. Then it fully redraws the
  current state at the configured brightness, as after a replug.
- Resume without the sleep signal: when the main loop sees a wall-clock jump much longer than a tick (macOS, no
  logind, or a missed signal), it treats the jump as a resume and forces a full redraw. Otherwise the panel could
  keep a stale frame if the USB link survived the sleep.
- When logind or the system bus is missing, the daemon logs it once and runs as today, without the sleep handling.
- Hibernate and hybrid sleep emit the same signal and get the same handling. Shutdown is already covered by SIGTERM.
- Out of scope: native macOS sleep notifications (IOKit). On macOS only the clock-jump redraw applies. Also out of
  scope: turning the screen off on screen lock or monitor DPMS-off without a system sleep.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `activity-display`: new requirement "Sleep and resume": the screen turns off before system sleep and is fully
  redrawn after resume.

## Impact

- `crates/turzx-claude`: new `src/power/` module (a sleep-signal backend on its own thread, modelled on
  `src/input/`), and suspend state and the clock-jump check in `daemon.rs`.
- New Linux-only dependency `zbus` (MIT, pure Rust, blocking API). Needs a `deny.toml` licence check and a
  regenerated `THIRD-PARTY-NOTICES.txt`.
- `crates/turzx` (driver) is unchanged: it already has `screen_off`, `close` and reconnect.
- The hook and statusline hot path is unaffected: the D-Bus connection is created only by `run`.
- README: a note on sleep behaviour.
