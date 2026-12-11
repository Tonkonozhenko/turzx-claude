# Proposal

## Why

After a reboot the screen keeps blinking even while the user types in the waiting session. The systemd user
service starts together with KWin (both at 20:14:24 on 2026-12-11), before KWin exports `WAYLAND_DISPLAY` into
the user manager's environment. The daemon checks for a Wayland session once at startup, finds no variable,
logs "no input-idle backend for this session", and never checks again. Typing detection stays off until the
daemon is restarted by hand. Runs restarted after login worked, as the `idle-notify: watching` log lines show.

## What Changes

- On Linux the daemon keeps trying to reach the Wayland input-idle source instead of giving up at startup. It
  retries until a compositor is reachable, using the retry loop that already handles a lost connection.
- When the process environment has no `WAYLAND_DISPLAY`, the daemon finds the compositor socket in
  `$XDG_RUNTIME_DIR` itself (`wayland-N`, not `*.lock`), so a process started before the desktop still
  connects once the compositor is up.
- The "no input-idle backend" message is logged once, and repeated retries log at debug level only, so X11 or
  headless sessions don't flood the journal.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `activity-display`: "Blinking yields to user input" also covers an input source that only becomes
  available after the daemon started (desktop session started later, or compositor restarted).

## Impact

- Code: `crates/turzx-claude/src/input/mod.rs` (backend selection), `crates/turzx-claude/src/input/wayland.rs`
  (socket discovery, connect via a socket path).
- No new dependencies (`wayland-client` already has `Connection::from_socket`). No config or unit-file changes.
- Docs: the input-idle note in `CLAUDE.md`.
