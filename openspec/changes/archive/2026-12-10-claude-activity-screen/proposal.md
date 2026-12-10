# Proposal

## Why

Several Claude Code sessions often run in parallel in different terminals, and a session that is blocked on a permission prompt or waiting for the next instruction goes unnoticed until the user switches to its window. A Turing UsbMonitor 3.5" IPS screen (`/dev/serial/by-id/usb-Turing_UsbMonitor_USB35INCHIPSV2-if00`, USB `1a86:5722`) is already plugged into the PC and idle. It can act as an always-visible status board for Claude activity that blinks when a session needs the user.

## What Changes

- A Rust daemon, `turzx-claude`, runs as a systemd **user** service, collects Claude Code activity on this machine, and renders it on the screen in landscape 480×320.
- The code is a Cargo workspace with two packages:
  - **`turzx`** (library, generic): drives the TURZX/Turing rev-A USB screen: port discovery, the rev-A serial protocol, a `Display` trait with a simulator, a canvas with shapes and TTF text, dirty-tile diffing and RGB565 upload. It knows nothing about Claude Code, so other projects (system stats, build status) can drive the same screen.
  - **`turzx-claude`** (the app): Claude Code tracking, the dashboard and idle screens, blink policy, input-idle backends, config, the daemon loop, and the `hook` / `statusline` / `install-hooks` / `status` / `render` subcommands.
- Activity is read from data Claude Code already writes locally:
  - `~/.claude/sessions/<pid>.json`: live sessions with `status`, `name`, `cwd`, `startedAt`, `updatedAt`.
  - `~/.claude/projects/<project>/<session>.jsonl`: per-session transcript with `ai-title`, `cost-state` (cost, tokens per model, lines added and removed) and per-message `usage`.
- Claude Code hooks (`Notification`, `PermissionRequest`, `UserPromptSubmit`, `PreToolUse`, `Stop`, `SessionStart`, `SessionEnd`) are added to `~/.claude/settings.json`. Each runs `turzx-claude hook`, which appends a tiny event to a local state file, so the daemon learns within a second that a session is waiting for permission or input. The session registry has no such state.
- The status line command is wrapped as `turzx-claude statusline --wrap '<original>'`, which records plan usage (5-hour and weekly %) and passes the original output through.
- Dashboard screen shows: a header with clock and aggregate counters; one card per live session (name, project, status, elapsed time, last activity); recently finished sessions; today's totals (sessions, tokens, cost, lines changed); plan usage.
- **Attention alert**: when any session needs input, its card is highlighted and the screen blinks (brightness pulse plus an accent border) until the session resumes or the user starts typing.
- Idle mode: with no live sessions and no recent activity, the screen dims and shows a minimal clock and today's summary.
- Visual design for the screen (dashboard, attention state, idle state) created in Figma as the reference for rendering.

## Capabilities

### New Capabilities
- `claude-activity-tracking`: discovering Claude Code sessions on the local machine and deriving their live state (working, waiting for input, needs permission, idle, ended), recent history and usage totals from Claude Code's local files and hook events.
- `activity-display`: rendering the activity model on the Turing 3.5" screen: layout, refresh behavior, attention blinking, idle/dim mode, and resilience to the device being unplugged.

### Modified Capabilities
- None. There are no existing specs.

## Impact

- **New code**: Cargo workspace (`Cargo.toml`, `crates/turzx/`, `crates/turzx-claude/`), a systemd user unit and a udev rule in `contrib/`.
- **Dependencies** (pure Rust, no C libraries besides libc):
  - `turzx`: `serialport`, `tiny-skia`, `ab_glyph`, `rustybuzz`, `png`, `thiserror`, `log`
  - `turzx-claude`: `turzx`, `serde`/`serde_json`, `shlex`, `toml`, `clap`, `chrono`, `env_logger`, `signal-hook`, `libc`, `wayland-client` + `wayland-protocols`
- **Licence**: Apache-2.0 for the whole repository. The bundled Inter and JetBrains Mono fonts are SIL OFL 1.1, which permits bundling. Every crate dependency must be under a permissive licence compatible with Apache-2.0.
- **System**: the user must be in the `dialout` group to open `/dev/ttyACM0`; alternatively, a udev rule grants the user access to that device. The current user `alex` is **not** in `dialout`.
- **User config**: `~/.claude/settings.json` gains hook entries and a status line wrapper, merged with a backup and without losing the user's original status line command.
- **Reads only**: the daemon never writes into `~/.claude/` except through the hooks it installs. It relies on undocumented internal file formats (`sessions/*.json`, transcript record types), which may change between Claude Code versions.
