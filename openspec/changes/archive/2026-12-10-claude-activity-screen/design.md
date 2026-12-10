# Design

## Context

See proposal.md for motivation. Observed state on this machine (2026-12-10):

- **Screen**: USB `1a86:5722`, serial `USB35INCHIPSV2`, product "UsbMonitor". It appears as `/dev/ttyACM0` (`crw-rw---- root:dialout`). Native size is 320×480 portrait; landscape orientation gives 480×320. It speaks the Turing "rev-A" serial protocol:
  - The port runs at 115200 baud with RTS/CTS and a 1 s timeout.
  - Commands are a 6-byte header that packs `x, y, ex, ey` (10/10/10/12-bit) and a command byte.
  - HELLO is 6 × `0x45` followed by a 6-byte read. This screen does not answer, which identifies the Turing 3.5".
  - SET_ORIENTATION is a 16-byte packet: byte 6 = `orientation + 100`, bytes 7–10 = width and height big-endian. Landscape = 2, reverse landscape = 3.
  - Brightness is sent inverted: `255 - level*255/100`.
  - DISPLAY_BITMAP takes inclusive end coordinates, then RGB565 little-endian pixels written in `width*8`-byte chunks.
  - Throughput is about 165 KB/s: a full frame takes 1.9 s, a 480×3 strip 18 ms.
- **Claude Code data** (CLI v2.1.341):
  - `~/.claude/sessions/<pid>.json`: one file per running session, with `pid`, `sessionId`, `cwd`, `name`, `status` (`busy`/`idle`/`waiting`), `startedAt`, `updatedAt`, `statusUpdatedAt` (epoch ms), `procStart`, `kind`, `entrypoint`.
  - `~/.claude/projects/<cwd-slug>/<sessionId>.jsonl` transcripts. Record types used: `ai-title` (`aiTitle`), `cost-state` (`totalCostUSD`, `modelUsage`, `totalLinesAdded/Removed`, `startTime`, `totalDuration`), `assistant` (`timestamp`, `message.model`, `message.usage`), and user records carrying `toolUseResult` (`structuredPatch`, `backgroundTaskId`) or a `<task-notification>` message.
  - `~/.claude/stats-cache.json` is stale (last computed 2026-06-08), so it is not used.
  - `~/.claude/settings.json` contains `statusLine: ccstatusline`, which must be kept.
- The user is **not** in `dialout`.
- **Visual reference**: Figma file "Turzx 3.5 — Claude activity screen", https://www.figma.com/design/2qQldwLmhxtjOeRBpfvB2X. It contains:
  - a `SessionCard` component with variants Working / Permission / Your turn / Idle
  - colour variables in the `Screen` collection
  - four screens: Dashboard, Attention blink A, Attention blink B, Idle

## Goals / Non-Goals

**Goals:**
- One small daemon; the screen state lags reality by ≤2 s.
- Pixel layout follows the Figma frames: same tokens, fonts (Inter + JetBrains Mono), and 480×320 geometry.
- Rendering is testable without hardware, through a simulated display and golden images.
- `turzx-claude hook` runs in ≤5 ms wall time.
- No C libraries at build or run time other than libc: no libudev, no libwayland, no FreeType.
- The `turzx` package is usable on its own: no Claude, config, JSON or Wayland dependency.

**Non-Goals:**
- No interaction from the screen (it has no touch or buttons). Acknowledging an alert means acting in the terminal.
- No remote, cloud or claude.ai web sessions; only sessions on this PC.
- No Anthropic API or Admin API usage. Plan usage comes only from the status line input.
- No async runtime.
- No Windows support. The macOS input backend is compiled with `cfg(target_os = "macos")`, but the daemon is only verified on Linux.

## Decisions

### D1. Cargo workspace: generic `turzx` library + `turzx-claude` app
```
Cargo.toml                    # [workspace] resolver 3, members = ["crates/*"], shared [workspace.package] / [workspace.dependencies]
crates/turzx/                 # library, generic screen toolkit
  src/{lib, port, reva, protocol, display, sim, canvas, text, diff, error}.rs
  examples/smoke.rs           # hardware check: colour fills, strip timing, brightness pulse
crates/turzx-claude/          # binary turzx-claude
  src/main.rs (clap) + model, claude::{registry, transcript, events, pricing, limits}, tracker,
      render::{theme, format, renderer, demo}, blink, input::{wayland, macos}, config, daemon,
      hook, statusline, hooks_install
  assets/fonts/, tests/golden/
```
The boundary is the question "would a CPU-stats dashboard need it?":
- **`turzx`**: port discovery, the rev-A protocol, the `Display` trait and simulator, the canvas with shapes and text, dirty-tile diffing, and RGB565 packing.
- **`turzx-claude`**: everything about Claude Code, the layout and theme, the blink and idle policy, input-idle detection, config and the daemon.

`turzx` must not depend on `serde_json`, `clap`, `chrono`, `toml`, `wayland-*` or `env_logger`. A crate-graph check enforces this (D11). The workspace crates set `publish = false`.

The app binary is called `turzx-claude` and not `turzx`, so that the package name `turzx` always means the generic library. Config and state live under `~/.config/turzx/` and `~/.local/state/turzx/`; the unit is `turzx.service`.

### D2. Rev-A driver (`turzx`)
`turzx::RevA` implements the protocol facts in Context on top of `serialport` (`default-features = false`, so no libudev). The screen size comes from the HELLO probe (3.5" or no answer: 320×480; 5": 480×800; 7": 600×1024). Orientation is a parameter; the app requires 480×320 landscape.

`turzx::port::find(Selector)`:
- `Selector::Auto` tries `/dev/turzx`, then scans `/sys/class/tty/ttyACM*/device/../{idVendor,idProduct,serial}` for serial `USB35INCHIPSV2` or `1a86:5722`. This keeps discovery dependency-free.
- `Selector::Path(p)` checks that the path exists.

`EACCES` maps to `DeviceError::Permission`, and the message carries the udev/dialout hint. A `Display` trait (`size`, `open`, `close`, `connected`, `set_brightness`, `show(&Canvas, Rect)`, `screen_off`) has two implementations: `RevA`, and `Sim` (in-memory frame, brightness log, sent rects, failure injection, optional PNG dump). `show` packs only the given rect to RGB565 and uploads it in `width*8`-byte chunks.

*Licensing*: the driver is written from the protocol facts (packet layouts, command codes, chunk size), not translated from the GPL-3.0 turing-smart-screen-python driver. Tests use byte vectors worked out from the protocol, not copied code.

### D3. State sources: registry polling + hook event log
- **Registry**: poll `~/.claude/sessions/*.json` every 1 s. It is cheap (few files) and authoritative for liveness. Check the pid with `kill(pid, 0)` and compare `procStart` against `/proc/<pid>/stat` field 22, to guard against pid reuse.
- **Hooks**: the registry cannot tell "waiting for permission" from "finished turn". `turzx-claude hook` is registered for `Notification`, `PermissionRequest`, `Stop`, `UserPromptSubmit`, `PreToolUse`, `SessionStart` and `SessionEnd`. It reads at most 1 MB of hook JSON from stdin and appends one line `{ts, session_id, event, notification_type?, tool?, reason?}` (strings capped at 200 characters) to `$XDG_STATE_HOME/turzx/events.jsonl`, in a single `write` on an `O_APPEND` fd with mode 0600. It always exits 0. `main` dispatches it before clap and logging are set up.
- **Precedence**: the newest signal wins. An attention state set by a hook is cleared by `UserPromptSubmit`, `PreToolUse` (the permission was granted, so a tool runs) or `SessionEnd`, or when the registry `statusUpdatedAt` is newer than the hook event and reports `busy`.
- **Questions**: `AskUserQuestion` arrives as `PermissionRequest` followed by `Notification(permission_prompt)`. It is the user's turn, not a permission decision, so it maps to `waiting-input` with the detail "question", timed from the question.
- **Background tasks**: a background Bash records `toolUseResult.backgroundTaskId`; when the task ends Claude Code injects a user message starting with `<task-notification>` (with `<task-id>`) and the model resumes on its own. A session that finished its turn while a task is still running therefore counts as `working` ("N bg task"). Tasks without a notification stop counting after 12 h.
- *Alternative*: use the session messaging sockets (`/run/user/1000/cc-socks/<pid>.sock`). Rejected because the protocol is undocumented and private. Hooks are a supported, documented extension point.

### D4. Transcript reading is incremental and tolerant
Records are deserialised as `serde_json::Value` and read through small helpers that return `Option`, so a field whose type changes is ignored rather than rejecting the record. Lines are pre-filtered by substring before JSON decoding. For each session, remember the byte offset into its JSONL and read only the appended lines, ignoring a partial last line. Keep the last `ai-title` and the last `cost-state`; use `cost-state` for cost, tokens and lines when present, otherwise sum `assistant.message.usage` per `message.id`, deduplicated because streamed records repeat ids. Message text never reaches a struct field.

For daily totals, scan transcripts with mtime today and attribute each one by its timestamps.

### D5. Rendering: full frame + dirty tiles
- `turzx::Canvas` wraps a `tiny_skia::Pixmap` and offers the primitives the app uses: fill, rect, rounded rect, ellipse, blit, text, text width and truncation with an ellipsis (binary search over measured widths).
- Text is shaped with `rustybuzz` (pure-Rust HarfBuzz: GPOS kerning, ligatures, fractional advances) and rasterised with `ab_glyph`. Inter kerns through GPOS only; a `kern`-table layout made every string about 1 % wider and truncated titles one character early. Anchors: horizontal left, centre or right; vertical "middle" (halfway between ascender and descender).
- The app embeds Inter and JetBrains Mono with `include_bytes!`, so the binary is self-contained.
- The whole 480×320 frame is rendered each tick and diffed against the last frame sent on 32×32 tiles, keeping the bounding box of changed pixels per tile. Only those rects are sent. Fixed layout regions were rejected: the 3 px attention frame would force a full-screen redraw on every blink.
- *Alternatives*: `cosmic-text` brings font discovery, line breaking and caches a single-line renderer does not need (its shaping core is `rustybuzz`, used directly); `fontdue` has no GPOS kerning; `imageproc` + `rusttype` relies on an unmaintained rasteriser.

### D6. Blinking via brightness, gated by input idle
Brightness is a single tiny command, so pulsing between `blink_high` (100) and `blink_low` (~35) at 1 Hz costs nothing on the link. The border on/off of the attention card and the outer frame is drawn in the same tick, as in Figma frames "blink A" and "blink B". After `blink_limit` (10 min) brightness stays at normal but the borders stay on.

Blinking while the user is already typing the reply is noise, but Claude Code has no hook for typing in the prompt box (`UserPromptSubmit` fires only on Enter). The daemon therefore asks the OS for input idle time. `InputActivity` is fed by a backend thread:
- **Wayland**: `wayland-client` (pure-Rust backend) and `wayland-protocols` (`staging`) provide `ext_idle_notifier_v1::get_input_idle_notification` with a 2 s timeout (KWin, Sway, Hyprland, Mutter >= 47).
- **macOS**: poll `ioreg -c IOHIDSystem -d 4 -k HIDIdleTime` every 0.5 s (no Accessibility permission needed).
- **No backend** (X11, unsupported compositor): it always blinks.

Rule: pulse when a session waits and there was no input since it started waiting, or no input for `blink_resume_idle` (60 s); otherwise a steady border. Focus detection was rejected: Wayland gives no portable way to know the focused window, and any key press is a good enough "I'm here" signal.

All type and controls are about 1.25x the first Figma draft for legibility on the 3.5" panel. The recent strip shows one row, and the header shows two counters, `working` and `waiting`.

### D7. Process model, signals, logging
`daemon::run` is a single synchronous loop ticking every 250 ms. Each tick it reads new hook events, refreshes the snapshot (every 1 s, or at once when events arrive), picks the blink phase, renders, and sends the changed pixels. SIGTERM and SIGINT set an `AtomicBool` through `signal-hook`; on exit the daemon calls `screen_off` and closes the port. A lost screen is retried every 3 s and fully redrawn on reconnect.

The tracker, blink controller and daemon take `now: f64` (epoch seconds) as a parameter, so tests inject the clock; `chrono::Local` provides local-day boundaries.

`turzx` logs only through the `log` facade. The app installs `env_logger` writing to stderr without timestamps so journald adds its own; `-v` switches to debug. It is shipped as a systemd **user** unit (`turzx.service`, `Restart=on-failure`).

### D8. Device access
Add a udev rule, `/etc/udev/rules.d/60-turzx.rules`, matching `ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="5722", ATTRS{serial}=="USB35INCHIPSV2"`, with `TAG+="uaccess"` and `SYMLINK+="turzx"`. This gives the logged-in user access without joining `dialout`, and a stable `/dev/turzx` path. `ModemManager` may probe new ttyACM devices and garble the protocol, so the rule also sets `ENV{ID_MM_DEVICE_IGNORE}="1"`.

### D9. Config and CLI
`~/.config/turzx/config.toml` holds the keys listed in the display spec; unknown keys warn, out-of-range values fail. `turzx-claude` subcommands:
- `run [--simulate PNG]`
- `status [--json]`
- `render --demo -o DIR`: renders the Figma scenarios to PNG, for review without hardware
- `install-hooks [--command] [--no-statusline]` / `uninstall-hooks`
- `hook`, `statusline [--wrap CMD]` (run by Claude Code)

### D10. Settings and status line integration
`install-hooks` defaults the hook command to `std::env::current_exe()` + ` hook`, merges idempotently (an existing entry of ours is refreshed in place), backs up `settings.json` first, writes atomically and keeps key order. The status line is wrapped as `turzx-claude statusline --wrap '<original>'` (shell-quoted). The wrapper saves `rate_limits.five_hour` / `seven_day` to `limits.json` atomically, then runs `sh -c '<original>'` with the same stdin and exits with its status. `uninstall-hooks` removes our entries and restores the original command.

### D11. Tooling, licences and the crate boundary
`rust-toolchain.toml` pins the stable channel (1.99) with `rustfmt` and `clippy`. Workspace: `edition = "2024"`, `resolver = "3"`, `publish = false`, shared versions in `[workspace.dependencies]`. `Cargo.lock` is committed and every cargo command runs with `--locked`.

`.pre-commit-config.yaml` runs the pre-commit-hooks block plus local `system` hooks:

| Hook | Command | Runs on |
| --- | --- | --- |
| fmt | `cargo fmt --all --check` | Rust files |
| clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | Rust files, manifests |
| licenses | `cargo deny check licenses` | `Cargo.toml`, `Cargo.lock`, `deny.toml` |
| notices | `scripts/notices.sh`, then `git diff --exit-code THIRD-PARTY-NOTICES.txt` | manifests, `about.*`, font licences |
| crate-graph | `scripts/check-crate-graph.sh` | `Cargo.toml` files |

Licence policy:
- **`deny.toml`**: a permissive allowlist: 0BSD, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2/3-Clause, CC0-1.0, CDLA-Permissive-2.0, ISC, MIT, MPL-2.0, Unicode-3.0 and Zlib. GPL-family licences are deliberately left out, with a comment saying so. `confidence-threshold = 0.93`. `[licenses.private] ignore = true`.
- **`about.toml`** / **`about.hbs`**: the same accepted list and a plain-text template.
- **`THIRD-PARTY-NOTICES.txt`**: generated by `scripts/notices.sh` (`cargo about generate --locked --fail about.hbs`, then each `crates/turzx-claude/assets/fonts/*-OFL.txt`). The release binary embeds the fonts, and OFL 1.1 §2 requires the copyright notice and licence to accompany every copy.

Project licence: **Apache-2.0**, set once in `[workspace.package]`. The root `LICENSE` holds the text; `NOTICE` names the project, points to `THIRD-PARTY-NOTICES.txt` and flags the mascot.

| Item | Licence | Compatible with Apache-2.0 | Condition |
| --- | --- | --- | --- |
| Inter (`Inter-{Regular,Medium,SemiBold}.ttf`) | SIL OFL 1.1, no Reserved Font Name | yes, bundling is explicitly allowed | ship the copyright notice and OFL text; do not sell the fonts on their own; keep them unmodified (subsetting would create a Modified Version that must stay OFL) |
| JetBrains Mono (`JetBrainsMono-{Regular,Bold}.ttf`) | SIL OFL 1.1, no Reserved Font Name | yes | same as Inter |
| crate dependencies | `deny.toml` allowlist | yes | `cargo deny` enforces it. The MPL-2.0 dependency (`serialport`) is fine unmodified |
| golden PNGs, demo output | our own render output | yes | they show the OFL fonts rendered, which OFL does not restrict |

`scripts/check-crate-graph.sh` reads `cargo metadata` with `jq` and fails when `turzx` depends on `turzx-claude`, when `turzx` gains a normal dependency outside its allowlist (`serialport`, `tiny-skia`, `ab_glyph`, `rustybuzz`, `png`, `thiserror`, `log`), or when a workspace crate is missing from its table.

### D12. Tests and golden images
- **`turzx`**: RevA packet encoding against byte vectors (header packing, orientation packet, brightness inversion, chunking) through a fake transport, a sysfs discovery fixture tree, diff tiles, text width and truncation.
- **`turzx-claude`**: tracking, transcripts, registry, hooks install, blink, input backends (a fake Wayland compositor over a Unix socket), the daemon loop on `turzx::Sim`, and subprocess tests for `hook` and `statusline`.
- `crates/turzx-claude/tests/render.rs` compares against `tests/golden/`: more than 24 levels of difference on fewer than 40 pixels fails. `UPDATE_GOLDEN=1` rewrites the goldens, which are then reviewed by eye against the Figma frames.

## Risks / Trade-offs

- [Undocumented Claude Code file formats change] → All parsing goes through tolerant `Value` helpers (spec: Tolerate unknown data). Hooks are the primary attention signal because they are a documented API.
- [Hook command slows Claude down] → Native binary, dispatched before any setup, one append, exit 0; measured under 5 ms. Timeout set to 2 s in the hook config.
- [Missed `Stop` / `UserPromptSubmit` events (crash, killed terminal)] → Registry liveness check and the `idle` threshold eventually clear stale attention.
- [Rev A full redraws are slow and can tear] → Dirty-tile updates, and full redraws only on connect.
- [`wayland-protocols` staging API churn] → Pin the minor version. A backend failure falls back to "always blink".
- [A copyleft dependency slips in through a transitive update] → The `cargo deny` hook fails the commit.
- [Screen burn-in on IPS is low but non-zero] → Idle mode dims to 10% and shifts the clock position by a few pixels every few minutes.
- [Privacy: titles could reveal sensitive project names on a visible screen] → A `privacy` config option shows only project names. No message text is ever rendered (spec).
- [The idle-screen mascot is pixel art traced from Claude Code's startup banner; it is Anthropic brand artwork, so Apache-2.0 cannot license it] → Fine for personal use. Before publishing, replace it with original art or get permission; `NOTICE` flags it until then.

## Migration Plan

This is a new install. The steps:

1. `cargo install --locked --path crates/turzx-claude`.
2. Install the udev rule and reload; replug the screen.
3. `turzx-claude install-hooks`.
4. Copy `contrib/turzx.service`, then `systemctl --user enable --now turzx`.

To roll back: `systemctl --user disable --now turzx`, `turzx-claude uninstall-hooks` (restores the original status line), remove the udev rule, `cargo uninstall turzx-claude`.

## Hardware verification (2026-12-10)

Run against the installed `turzx-claude` service on the mounted screen (`flip = true`):

| Check | Result |
| --- | --- |
| Smoke example | colour fills and brightness pulse correct; open 1.04 s (HELLO read timeout), full frame 1.87 s, 480x3 strip 17.9 ms; `--flip` needed for this mounting |
| Unplug and replug | loss detected on the next write, one "not found" log line, reconnected 1 s after replug, full redraw |
| PERMISSION blink on a Bash prompt | pulses at once, stops within 1 s of approving |
| Keypress during a blink | stops the pulse, steady highlight; pulsing resumes after 60 s idle |
| Parallel sessions | ordering correct; `AskUserQuestion` shows YOUR TURN · question; a session with a running background task shows WORKING · 1 bg task |
| `systemctl --user stop turzx` | screen off ("screen off, bye"); comes back on start |
| Resource use | 3.2 s CPU over 90 s, 22 MB peak |
