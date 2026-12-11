# Design

## Context

- `input::select_backend()` runs once from `create_input_activity()`. On Linux it returns the Wayland backend
  only if the daemon's own environment has `WAYLAND_DISPLAY`. Otherwise it returns `None`, and
  `InputActivity` stays unavailable for the life of the process.
- `InputActivity::start` already restarts a failing backend every `RETRY_EVERY` (30 s) and marks input
  unavailable in between, which means plain blinking. A compositor restart is already handled once the
  backend has been selected.
- `WaylandIdleBackend::run` connects with `Connection::connect_to_env()`. That reads `WAYLAND_DISPLAY` from
  the process environment, which a running process never sees change.
- The unit (`contrib/turzx.service`) is `WantedBy=default.target`. At boot the user manager starts it in the
  same instant as `plasma-kwin_wayland.service`, before KWin imports `WAYLAND_DISPLAY=wayland-0`.

## Goals / Non-Goals

**Goals:**
- Input detection starts by itself once the compositor is up, however early the daemon started.

**Non-Goals:**
- X11 input idle (still no backend there).
- Choosing among several concurrent Wayland sessions of the same user. The first socket that accepts wins.

## Decisions

1. **Always select the Wayland backend on Linux, and resolve the display on each connect attempt.** The
   one-shot environment check moves into `run()`. When nothing is found, `run()` returns an error and the
   existing 30 s retry loop takes over. This reuses the restart path and adds no new timer or thread.
   - Alternative: keep the up-front check and poll the environment. Rejected, because a process's own
     environment never changes after start.

2. **Discover the socket: `WAYLAND_DISPLAY` first, then scan `$XDG_RUNTIME_DIR`.** Candidates, in order:
   - `WAYLAND_DISPLAY` from the environment, as an absolute path or a name relative to `XDG_RUNTIME_DIR`.
   - Then every `wayland-*` entry in `XDG_RUNTIME_DIR` that is a socket and does not end in `.lock`, sorted by
     name.

   The backend tries each candidate with `UnixStream::connect` + `Connection::from_socket` and keeps the first
   that connects, so a stale socket file is skipped. The candidate list is a pure function of
   `(Option<OsString>, &Path)` plus a directory listing. That lets tests cover it without touching process
   environment variables, which the existing `wayland` test already sets and parallel tests would race on.
   - Alternative: read the user manager's environment over D-Bus
     (`org.freedesktop.systemd1.Manager.Environment`) with the existing `zbus`. It is exact, but it pulls in the
     async-only zbus API for this, depends on systemd, and still fails until KWin imports the variable.
     Rejected: the socket appears earlier than the variable and needs no IPC.
   - Alternative: change the unit to `WantedBy=graphical-session.target` / `PartOf=graphical-session.target`.
     That fixes only systemd starts, not a compositor restart or a manual start from a TTY, and changes when
     the screen comes on. Rejected as the fix. It could be added later on its own.

3. **Logging.** The backend tracks whether it has already reported "no Wayland display found". It logs at
   info once, then at debug on later attempts, and logs the existing `idle-notify: watching ...` info line
   once it connects. On X11 or headless Linux this costs one directory listing every 30 s.

## Risks / Trade-offs

- [Another user-owned compositor socket (a nested or test compositor) sorts before the real one] → The
  environment variable wins when present. Without it, `wayland-0` is normally the session compositor, and a
  wrong pick only reports that compositor's input idle time, which never causes extra blinking.
- [Up to 30 s after login before typing detection works] → Blinking is the safe fallback, and a waiting
  session within 30 s of boot is rare. `RETRY_EVERY` stays as it is.

## Migration Plan

Reinstall the binary and restart the service. No config or unit changes. Rollback: reinstall the previous
binary.
