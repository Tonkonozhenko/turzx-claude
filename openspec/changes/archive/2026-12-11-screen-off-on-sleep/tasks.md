# Tasks

## 1. Dependency

- [x] 1.1 Add `zbus` (latest release, minimal features with the blocking API) as a Linux-only dependency through
  `[workspace.dependencies]` and `crates/turzx-claude/Cargo.toml`. Verify that `cargo build --locked` (after one
  `cargo update -p zbus` to write the lockfile) and `pre-commit run --all-files` pass: cargo-deny licences and the
  crate graph.
- [x] 1.2 Regenerate `THIRD-PARTY-NOTICES.txt` with `scripts/notices.sh`. Verify that the notices hook in
  `pre-commit` passes.

## 2. Power state and daemon handling

- [x] 2.1 Add `src/power/mod.rs` with `PowerState`: a shared `sleeping` flag, a `resumed` counter, and a
  confirm-off handshake with a timeout. Add the `SleepBackend` trait and a retrying runner thread, mirroring
  `src/input/mod.rs`. Unit tests: the handshake returns on confirm, and it returns after the timeout when the
  daemon never confirms.
- [x] 2.2 `Daemon::new` takes an `Option<PowerState>`. While sleeping, `step` turns the screen off and closes it
  once, ignoring errors, and confirms the handshake. After that it does no render, push or reconnect, but the
  tracker and tail still advance. Test with `Sim`: after a sleep, the screen is off and disconnected, and
  `sent` stays empty during 30 s of steps.
- [x] 2.3 On resume (counter changed) or a wall-clock gap greater than `RESUME_GAP` (30 s) between steps: reset
  `shadow`, `brightness` and `next_connect`. Tests: resume gives a full redraw in full-width bands and the
  configured brightness. A 60 s clock jump with the link still connected also gives a full redraw.
- [x] 2.4 Check `sleeping` between upload batches in `push` (next to `tail.has_new()`) and in the `run` poll
  slices. Test with a `Hooky`-style display that sets sleeping after batch 2: no batch 3 is sent, and the screen
  ends off.

## 3. logind backend

- [x] 3.1 Add `src/power/logind.rs` (Linux): open the system bus and take a `Inhibit("sleep", "turzx-claude", …,
  "delay")` fd. Listen for `PrepareForSleep`: on `true`, set sleeping, wait for the handshake, then drop the fd.
  On `false`, clear sleeping, bump `resumed` and take a new fd. If the lock is denied, keep listening and warn
  once. If the bus is missing, log once and let the runner retry. Verify that `cargo build --locked` and clippy
  pass through `pre-commit`.
- [x] 3.2 Wire the backend into `daemon::build`. On non-Linux, pass a `PowerState` with no backend, so only the
  gap check applies. Verify with the full test suite: `cargo test --locked`.
- [x] 3.3 Hardware check on this machine: run the daemon, `systemctl suspend` while a session blinks, and wake up.
  Verify that the screen goes dark before sleep, the journal shows the off/resume lines, and the dashboard comes
  back within 10 s. Also try a 5 s suspend with `rtcwake -m mem -s 5`.

## 4. Docs

- [x] 4.1 README: describe the sleep behaviour (Linux: off before sleep via logind; elsewhere: redraw after
  wake-up). Add a line to `CLAUDE.md` facts on whether USB power and the CDC link survive suspend on this machine,
  from 3.3. Verify that the text matches the observed behaviour.

## Workflow follow-up

- Archive the change once implemented and verified on hardware.
