# Tasks

## 1. Wayland socket discovery

- [x] 1.1 In `input/wayland.rs`, add a pure candidate-list function `(env WAYLAND_DISPLAY: Option<OsString>, runtime_dir: &Path) -> Vec<PathBuf>`. Absolute env path as is, relative env name joined to the runtime dir, then sorted `wayland-*` socket entries without `.lock`, no duplicates. Verify with unit tests on a tempdir: env set, env absolute, env unset with `wayland-1` + `wayland-1.lock` + a regular file, and an empty dir.
- [x] 1.2 Make `WaylandIdleBackend::run` connect by trying each candidate (`UnixStream::connect` + `Connection::from_socket`), skipping ones that refuse. Return an error when none connects. Log "no Wayland display found" at info the first time and at debug after that (a flag on the backend struct). Verify that the existing `client_binds_notifier_and_tracks_idle` test still passes unchanged.

## 2. Backend selection

- [x] 2.1 In `input/mod.rs`, make `select_backend()` return the Wayland backend on every Linux session without checking `WAYLAND_DISPLAY`, and update the module docs to say so. Verify with `cargo test --locked -p turzx-claude input`.
- [x] 2.2 Add a test that the backend connects with no `WAYLAND_DISPLAY`, finding the socket only through the runtime-dir scan. Run it in the same test as the existing env-mutating one, or serialize the two, so parallel tests don't race on the environment. Verify with `cargo test --locked -p turzx-claude wayland`.
- [x] 2.3 Update the input-idle note in `CLAUDE.md`. The boot-time race (the daemon starts with KWin, before `WAYLAND_DISPLAY` is imported) is why the backend scans `$XDG_RUNTIME_DIR` and retries every 30 s. Verify that the note matches the code.

## 3. Integration

- [x] 3.1 Run `pre-commit run --all-files` and `cargo test --locked --workspace`, and verify that both pass.
- [x] 3.2 Install the binary (`cargo install --locked --path crates/turzx-claude`) and start it without `WAYLAND_DISPLAY` (`systemd-run --user -E WAYLAND_DISPLAY= ...`, or `env -u WAYLAND_DISPLAY turzx-claude run` after stopping the service). Verify that the log shows `idle-notify: watching keyboard/mouse activity`. Then restart the service and verify the same line in `journalctl --user -u turzx`.

## Workflow follow-up

- After the next reboot, verify in `journalctl --user -u turzx -b` that `idle-notify: watching` appears within 30 s of startup, and that typing stops blinking.
- Archive the change.
