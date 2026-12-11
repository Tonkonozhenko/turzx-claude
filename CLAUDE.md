# claude-turzx

Daemon (`claude-turzx`) that shows Claude Code session activity on a Turing/TURZX "UsbMonitor" 3.5" USB screen.
See README.md for install and usage. Specs: `openspec/specs/`. Design decisions and the hardware
verification are in `openspec/changes/archive/2026-12-10-claude-activity-screen/`.

## Facts not obvious from the code

- Cargo workspace with two crates:
  - `crates/turzx`: generic screen library (rev-A driver, canvas, text, dirty rects). It must not know about
    Claude. `scripts/check-crate-graph.sh` enforces its dependency allowlist.
  - `crates/claude-turzx`: the app (tracker, renderer, daemon, CLI).
- Device:
  - USB `1a86:5722`, serial `USB35INCHIPSV2`, rev-A protocol, 320x480 native, driven in landscape 480x320.
  - HELLO gets no answer (sub-revision Turing 3.5); open waits out the 1 s read timeout (1.04 s measured). The
    mounted screen needs `flip = true` (reverse landscape); the smoke example needs `--flip`.
  - Throughput ≈ 165 KB/s: a full frame takes 1.9 s and a 480x3 strip 18 ms, so always send dirty rects only.
    For the same reason card backgrounds take no state tint: a state change or card swap would resend whole cards.
  - The panel shows colour paler than a monitor (washed out even head-on at 100 % backlight). Fixed in the driver
    with a saturation boost on upload (`turzx::Tone`), set by `panel_saturation`; the mounted screen wants 2.4
    (picked with `examples/tone.rs`). The default is 1.0 (off). A gamma lift made it worse, so it's not the tone curve.
- The Rust driver is a clean-room implementation from the protocol facts. Never copy code from the GPL
  turing-smart-screen-python driver.
- Text is shaped with `rustybuzz`, because Inter kerns through GPOS only, and rasterised with `ab_glyph`. Without
  GPOS shaping every string is about 1 % wider and titles truncate one character early.
- Claude Code internals (CLI 2.1.341) are undocumented; parse them tolerantly as `serde_json::Value`:
  - `~/.claude/sessions/<pid>.json`: `status` is busy/idle/waiting (`waiting` = a prompt is open), and
    `procStart` = `/proc/<pid>/stat` field 22.
  - `AskUserQuestion` arrives as `PermissionRequest` + `Notification(permission_prompt)`; the tracker maps it to
    YOUR TURN ("question").
  - Background tasks: `toolUseResult.backgroundTaskId` when started, then a user message starting with
    `<task-notification>` (`<task-id>`, `<status>`) when done; the model resumes on its own, so the session counts
    as working meanwhile.
  - Transcript `cost-state` records appear only when a session ends. Live cost is estimated from `message.usage`
    with `claude/pricing.rs`.
  - Streamed assistant records repeat `message.id`; deduplicate by id.
  - Edit/Write results carry `toolUseResult.structuredPatch` (+/- lines), or `type: create` + `content`.
  - Remote Control writes `type: bridge-session` records. A non-empty `bridgeSessionId` (repeated while connected)
    means connected; one final record with `bridgeSessionId: ""` means it was turned off. Neither the registry
    file nor hook events carry this. Keep only the flag, never the ids.
  - `type: atis-latch` records (`atis`, `sessionId`) carry a server-assigned experiment id; the latest record
    decides, and `atis: ""` means not enrolled. Undocumented; the meaning comes from community
    reverse-engineering (it can change prompt and flags, not the model). Keep only the flag, never the id.
  - Subagent replies live in `<session>/subagents/*.jsonl`; main-transcript records may carry
    `isSidechain: true`, which the served-model check skips.
- No Claude Code hook fires while typing in the prompt box. "Stop blinking on typing" uses OS input idle time
  (`src/input/`):
  - Wayland `ext-idle-notify-v1`: verified on KWin. At boot systemd starts the daemon together with KWin, before
    `WAYLAND_DISPLAY` reaches the user environment, so the backend also scans `$XDG_RUNTIME_DIR` for `wayland-*`
    sockets and retries every 30 s instead of checking the variable once.
  - macOS `ioreg HIDIdleTime`: not yet tested on a Mac.
- Plan usage (5h/weekly %) exists only in the status line stdin (`rate_limits`). `claude-turzx install-hooks`
  wraps the user's statusLine command as `claude-turzx statusline --wrap '<orig>'` (the user's original:
  `ccstatusline`).
- Hook events (documented API) are the primary attention signal:
  - `PermissionRequest` and `Notification(permission_prompt)` → PERMISSION
  - `Stop` and `idle_prompt` → YOUR TURN
- `claude-turzx hook` and `statusline` are dispatched in `main` before clap and logging. Keep that path cheap:
  a hook run must stay under 5 ms in release builds.
- Prices in `claude/pricing.rs` were taken from the platform.claude.com pricing docs on 2026-12-10.
- Visual reference: Figma file `2qQldwLmhxtjOeRBpfvB2X`. After intentional visual changes, regenerate the golden PNGs
  in `crates/claude-turzx/tests/golden/` (`UPDATE_GOLDEN=1`) and review them.
- System sleep (`src/power/`): USB stays powered in deep suspend on this PC, so without the logind delay lock
  the panel stayed lit all night. Measured on 2026-12-11:
  - The screen is off 50 ms after `PrepareForSleep(true)`, about 2 s before the kernel suspends.
  - The CDC link survived the suspend (no re-enumeration), and the daemon reconnected and redrew about 1 s after
    resume.
  - zbus 6 has no blocking API: the backend drives the async API with `zbus::block_on` and must never block
    inside that future.
- The user is not in `dialout`. Device access comes from `contrib/60-turzx.rules` (uaccess).

## Conventions

- Run `cargo` with `--locked`. Linters run only through `pre-commit run` (fmt, clippy `-D warnings`,
  cargo-deny licences, notices, crate graph).
- Licence: Apache-2.0. No GPL/LGPL/AGPL dependencies; `deny.toml` holds the allowlist. After dependency changes,
  regenerate `THIRD-PARTY-NOTICES.txt` with `scripts/notices.sh`.
- The bundled fonts (OFL 1.1) must stay unmodified: no subsetting, no renaming.
- Never put prompt or response text into state, logs or the screen. Only titles and numbers.
