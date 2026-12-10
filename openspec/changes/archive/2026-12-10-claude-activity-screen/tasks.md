# Tasks

## 1. Workspace, tooling and device access

- [x] 1.1 Create the Cargo workspace (`turzx` library, `turzx-claude` binary, `rust-toolchain.toml`, edition 2024, resolver 3, `publish = false`) and verify `cargo build --workspace --locked` and `cargo run -p turzx-claude -- --help`
- [x] 1.2 Add `.pre-commit-config.yaml` (fmt, clippy `-D warnings`, cargo-deny licences, notices, crate graph) with `deny.toml`, `about.toml`/`about.hbs`, `scripts/notices.sh` and `scripts/check-crate-graph.sh`, and verify every hook passes and that adding `serde_json` to `turzx` fails the crate-graph check
- [x] 1.3 Add `LICENSE` (Apache-2.0), `NOTICE` and the generated `THIRD-PARTY-NOTICES.txt` including both OFL texts
- [x] 1.4 Add `contrib/60-turzx.rules` (uaccess, `/dev/turzx` symlink, `ID_MM_DEVICE_IGNORE`). After installing it and replugging, verify `ls -l /dev/turzx` resolves and is user-accessible
- [x] 1.5 Bundle Inter and JetBrains Mono TTFs with their OFL licence files in `crates/turzx-claude/assets/fonts/`

## 2. Screen library (`turzx`)

- [x] 2.1 Implement the protocol encoding (header packing, HELLO, orientation packet, inverted brightness, bitmap header, chunk size) with byte-vector tests
- [x] 2.2 Implement port discovery (`/dev/turzx`, sysfs scan by serial or VID:PID, explicit path) with a fixture sysfs tree test, and the permission hint
- [x] 2.3 Implement `RevA` (handshake, orientation, brightness, RGB565 rect upload, close on error) and `Sim` behind the `Display` trait, tested with a fake transport
- [x] 2.4 Implement the canvas (shapes, blit, crop, RGB565, PNG save/load), text with `rustybuzz` shaping and `ab_glyph` rasterising (width, truncation with ellipsis, anchors), and `diff::dirty_rects` on 32×32 tiles, with tests
- [x] 2.5 Add `examples/smoke.rs` (state colour fills, strip timing, brightness pulse 100→35→100) and verify on the physical screen; record the sub-revision and orientation in `CLAUDE.md`

## 3. Activity tracking (spec: claude-activity-tracking)

- [x] 3.1 Implement the domain model (`Session`, `SessionState`, `RecentSession`, `DailyTotals`, `ActivitySnapshot`) and verify ordering (permission before your-turn before working)
- [x] 3.2 Implement the registry reader with pid + `procStart` liveness check, tested with fixture files (live, stale pid, malformed JSON skipped)
- [x] 3.3 Implement the incremental transcript reader (byte offsets, `ai-title`, `cost-state`, usage deduplicated by message id, partial last line ignored, background task ids), tested with fixture JSONL including one asserting no message text is retained
- [x] 3.4 Implement the event tail (inode and rotation aware) and the state machine merging registry + hook events (precedence, clearing, idle threshold, `AskUserQuestion` as a question, running background tasks), with table-driven tests covering every scenario in the tracking spec
- [x] 3.5 Implement recent history, daily totals (local-day rollover) and plan limits, tested with a frozen clock across midnight

## 4. Rendering (spec: activity-display, Figma reference)

- [x] 4.1 Implement the theme constants from the Figma `Screen` variables and the formatting helpers, with tests
- [x] 4.2 Implement the renderer (header, cards, compact cards, "+N more", pills, mascot, recent strip, today row, limits footer, idle view with burn-in shift, `show_cost` / `privacy`) and the demo scenarios; verify `turzx-claude render --demo -o out` writes every scenario and matches the Figma screens
- [x] 4.3 Add golden-image tests per state and option, the blink-phase diff check, the clock-only header diff test and the blink-toggle-cheap test

## 5. Daemon (spec: activity-display)

- [x] 5.1 Implement the blink controller (1 Hz phase, fatigue limit, input-idle gating, resume delay) with clock-injected tests
- [x] 5.2 Implement the input backends: Wayland `ext-idle-notify-v1` (tested against a fake compositor, verified on KWin) and macOS `ioreg` polling
- [x] 5.3 Implement the daemon (250 ms tick, snapshot cadence, dirty-rect push, reconnect every 3 s with full redraw, permission hint, idle dim, SIGTERM/SIGINT → `screen_off`), tested on `Sim`
- [x] 5.4 Implement `run [--simulate PNG]`, `status [--json]` and logging; verify `status` lists the running sessions and `run --simulate` updates the PNG

## 6. Claude Code integration commands

- [x] 6.1 Implement `hook` (dispatched before any setup, one `O_APPEND` write, 0600, 200-character cap, always exit 0); verify with subprocess tests (no text recorded, garbage input exits 0, under 5 ms in release)
- [x] 6.2 Implement `statusline --wrap` (atomic `limits.json`, `sh -c` with the same stdin, output and exit status passed through), tested by wrapping `cat`
- [x] 6.3 Implement `install-hooks` / `uninstall-hooks` (backup, idempotent merge, key order kept, status line wrap and restore, `--no-statusline`, `--command`); verify on a copy of `settings.json`, then for real

## 7. Install and end-to-end check

- [x] 7.1 Add `contrib/turzx.service` (`ExecStart=%h/.cargo/bin/turzx-claude run`, `Restart=on-failure`), the README (install, commands, config, rollback, development, licence) and `CLAUDE.md`; verify by following the README: `cargo install`, `install-hooks`, `systemctl --user enable --now turzx` brings up the dashboard
- [x] 7.2 On the physical screen, check every display-spec scenario: unplug and replug, PERMISSION blink on a Bash prompt that stops on approve, a keypress that stops the blink, three parallel sessions in the right order, `systemctl --user stop turzx` turning the screen off. Record the results in design.md
