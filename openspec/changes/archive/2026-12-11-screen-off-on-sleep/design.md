# Design

## Context

- The daemon runs as a systemd **user** service (`contrib/turzx.service`). Suspend does not stop the service, so the
  SIGTERM path (`Daemon::shutdown` → `screen_off`) never runs on sleep.
- `daemon::run` is a single-threaded loop: `step(now)` every `TICK` (0.25 s), sleeping in `POLL` (25 ms) slices.
  OS signals come in through flags set by other threads (`signal_hook` flags; the input backend in `src/input/`
  feeds a shared `InputActivity`).
- On reconnect, `ensure_connected` already resets `shadow = None` and `brightness = None`, which gives a full redraw
  and resends the brightness. A write error closes the display and retries every `RECONNECT_EVERY`.
- The USB CDC device may re-enumerate during suspend or survive it, depending on the machine. Both cases must end in
  a full redraw.

## Goals / Non-Goals

**Goals:**
- The screen goes dark before the machine sleeps, reliably: not "maybe, if the loop happened to tick".
- After wake-up the screen comes back by itself through the existing reconnect path.
- The `turzx` library crate does not change.

**Non-Goals:**
- Native macOS sleep notifications (IOKit `IORegisterForSystemPower`). Leave this for a follow-up. The backend
  trait keeps room for it.
- Reacting to screen lock, DPMS or session switch.
- A config switch. Turning the screen off on sleep has no downside worth a knob.

## Decisions

### logind `PrepareForSleep` + delay inhibitor over the system bus

The daemon subscribes to `org.freedesktop.login1.Manager.PrepareForSleep(b start)` and holds a lock from
`Inhibit("sleep", "turzx-claude", "turn the USB screen off", "delay")`. A delay lock is granted to ordinary users
by the default polkit policy (`org.freedesktop.login1.inhibit-delay-sleep`). logind waits until every delay lock
is released or `InhibitDelayMaxSec` passes (5 s by default), so the daemon is guaranteed time to send `ScreenOff`
(a 6-byte write).

Alternatives:
- A `/usr/lib/systemd/system-sleep/` hook script: needs root install, runs outside the daemon, and the daemon owns
  the serial port. Rejected.
- `sleep.target` hooks in the user service: user managers don't get `sleep.target`. Rejected.
- Only the clock-jump check: it notices *after* resume, so the screen stays lit all night. It is kept only as a
  fallback for resume.

### `zbus` (blocking API) for D-Bus

`zbus` is pure Rust and MIT-licensed, has a `blocking` API, and needs no libdbus system library. The `dbus` crate
was rejected because it links libdbus (AFL/GPL dual licence; the deny policy must stay clean, and it adds a build
dependency). It is a Linux-only dependency (`[target.'cfg(target_os = "linux")'.dependencies]`), like
`wayland-client`. Enable the smallest feature set that gives a blocking connection on the system bus. Check the
crate graph and its licences with `cargo deny`.

### Backend thread → shared state → daemon loop

New module `src/power/` mirrors `src/input/`:

- `PowerState` (shared, `Arc`) holds `sleeping: AtomicBool` and a resume counter, `resumed: AtomicU64`.
- `SleepBackend` trait plus a `logind` backend running on its own thread. It retries with a back-off when the bus
  or logind is missing, and logs only once.
- The pre-sleep action must finish *before* the lock is released. The backend therefore must not just set a flag
  and drop the lock at once. On `PrepareForSleep(true)` it sets `sleeping` and waits on a handshake (a channel or
  condvar) until the daemon loop confirms that the screen is off. The wait has a timeout of about 2 s, well under
  logind's 5 s, so a wedged loop can never hold up sleep. Only then does it drop the inhibitor fd.
  On `PrepareForSleep(false)` it clears `sleeping`, bumps `resumed`, and takes a new lock.
- The daemon loop polls `sleeping` in its `POLL` sleep slices, as it polls `stop` and `tail.has_new()`. Worst case
  25 ms, plus one in-flight upload batch (about 50 ms, `BAND_BYTES`).

Why the loop and not the backend thread sends `ScreenOff`: the `Display` is owned by `Daemon` and is not `Sync`.
Sharing it would need a mutex around every upload. The handshake keeps one owner.

### Daemon behaviour

- `step` with `sleeping` set: on the first such step, send `screen_off` if connected, then `close()` and confirm
  to the backend. On later steps, skip rendering and `ensure_connected`. Tracker and event tail still advance, so
  the state is current on wake.
- A changed `resumed` counter, or a wall-clock gap greater than `RESUME_GAP` (30 s) since the previous step, gives
  `shadow = None`, `brightness = None` and `next_connect = 0`. The result is an immediate reconnect attempt and a
  full redraw. The gap check covers macOS and missed signals, and the case where the link survived but the panel
  lost its contents or backlight state.
- `push` is preemptible between batches. Also check `sleeping` there next to `tail.has_new()`, so a large redraw
  does not delay the screen-off.

### Testability

`PowerState` is injectable into `Daemon::new` (`Option<PowerState>`, like `input`). Tests drive it by hand with
`Sim`: set sleeping → assert `!is_on`, not connected, and no uploads while sleeping. Then resume → assert a full
redraw in full-width bands, as in `reconnect_after_unplug_redraws_fully`. Gap test: advance `TestClock` by 60 s
between steps with the link connected → assert a full redraw. The logind backend itself is checked by hand on the
machine (`systemctl suspend`).

## Risks / Trade-offs

- [The device re-enumerates on resume under a new `ttyACMn`] → Auto-detect by serial already handles this, and the
  reconnect retries every 3 s; the 10 s scenario budget allows for the 1.04 s open.
- [Polkit denies the delay lock (locked-down systems)] → Still subscribe to the signal without a lock. It is
  best-effort then: log a warning that screen-off before sleep may be missed.
- [The loop is blocked in a long upload when the signal arrives] → Preemption check in `push`, and the handshake
  timeout makes sure sleep is never held up past about 2 s.
- [USB power is cut during sleep anyway] → `screen_off` may fail with an I/O error. Ignore it, close, and confirm.
- [zbus pulls in async-io crates and grows the binary] → Accepted. Only `run` creates the connection; the hook and
  statusline paths never touch it, so the 5 ms hook budget is unaffected.

## Migration Plan

No config or state changes. Reinstall the binary and restart the user service. Rollback: install the previous
binary.
