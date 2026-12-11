<div align="center">

# claude-turzx

**A desk screen for your Claude Code sessions. It blinks when it's your turn.**

[![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)
[![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange?logo=rust)](rust-toolchain.toml)
![Linux | macOS](https://img.shields.io/badge/platform-Linux%20%7C%20macOS-lightgrey)
![Local only](https://img.shields.io/badge/telemetry-none-brightgreen)

<img src="docs/screenshots/attention.png" width="420" alt="Dashboard with a permission prompt, a finished turn and a working session">
<img src="docs/screenshots/many.png" width="420" alt="Compact list of six sessions; the first shows the Remote Control icon">

<sub>Rendered by <code>claude-turzx render --demo</code> from sample sessions, pixel for pixel what the panel shows.</sub>

</div>

`claude-turzx` puts Claude Code activity on a Turing / TURZX "UsbMonitor" 3.5" USB IPS screen
(USB `1a86:5722`, serial `USB35INCHIPSV2`), so you can leave a long task running and look up when it needs you:

- 🔔 **PERMISSION** and **YOUR TURN** make the screen blink, and it stops as soon as you start typing
- 📋 live sessions, the ones that need attention first, then recent ones
- 📡 a "((•))" icon on sessions driven through Remote Control (claude.ai or the mobile app)
- 📊 today's tokens, estimated cost, lines changed and plan usage
- 🕰️ a dimmed clock when nothing is running

No hardware yet? `claude-turzx render --demo -o out/` writes the screens as PNGs.
Design reference: [Figma](https://www.figma.com/design/2qQldwLmhxtjOeRBpfvB2X).

## How it works

| Source | What it gives |
| --- | --- |
| `~/.claude/sessions/<pid>.json` | live sessions, busy/idle |
| hook events → `~/.local/state/claude-turzx/events.jsonl` | permission prompt, turn finished, prompt submitted |
| `~/.claude/projects/*/<session>.jsonl` | titles, model, token usage, lines edited, Remote Control on/off |
| status line input → `~/.local/state/claude-turzx/limits.json` | plan usage: 5-hour session % and weekly % (Pro/Max/Ultra) |
| keyboard/mouse idle time (Wayland `ext-idle-notify`, macOS `HIDIdleTime`) | stop blinking when you start typing |
| systemd-logind `PrepareForSleep` (system D-Bus, delay inhibitor) | screen off before the computer sleeps |

When the computer suspends or hibernates, the screen turns off first (Linux, through logind), so it doesn't stay lit
all night. After wake-up it reconnects and redraws by itself. Without logind (macOS for now), the daemon notices the
pause after wake-up and redraws the whole screen.

Nothing leaves the machine. Prompt and response text is never read into the display or logs; only titles and
numbers are. Cost is an API-equivalent estimate from per-message token usage. The exact figure replaces it when a
session ends.

## Install

Needs a Rust toolchain (`rustup`; the pinned version in `rust-toolchain.toml` is fetched automatically).

```sh
git clone https://github.com/Tonkonozhenko/claude-turzx ~/projects/claude-turzx && cd ~/projects/claude-turzx
cargo install --locked --path crates/claude-turzx   # -> ~/.cargo/bin/claude-turzx

# 1. device access without the dialout group (+ stable /dev/turzx, ModemManager ignore)
sudo cp contrib/60-turzx.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=tty
# replug the screen, then check:
ls -l /dev/turzx

# 2. Claude Code hooks + status line wrapper for plan usage
#    (backs up ~/.claude/settings.json first; idempotent; --no-statusline to skip the wrapper)
claude-turzx install-hooks

# 3. service
mkdir -p ~/.config/systemd/user
cp contrib/claude-turzx.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now claude-turzx
journalctl --user -u claude-turzx -f
```


## Commands

```sh
claude-turzx status [--json]           # current snapshot in the terminal
claude-turzx run [--simulate out.png]  # foreground daemon (simulate = no hardware); -v for debug logs
claude-turzx render --demo -o out/     # PNGs of the reference screens
claude-turzx install-hooks | uninstall-hooks
cargo run -p turzx --example smoke -- [/dev/turzx] [--flip]   # hardware check: colours + brightness pulse
cargo run -p turzx --example tone -- [/dev/turzx] [--flip]    # pick panel_saturation: swatches per factor
```

`claude-turzx hook` and `claude-turzx statusline --wrap '<cmd>'` are what Claude Code runs; `install-hooks` sets
them up.

## Configuration

`~/.config/claude-turzx/config.toml`. Every key is optional; the defaults are shown:

```toml
port = "AUTO"                 # or "/dev/turzx", "/dev/ttyACM0"
flip = false                  # true = rotate 180° (depends on how the screen is mounted)
panel_saturation = 1.0        # colour boost for the panel (1.0 = off); pick it with the `tone` example (2.4 on the mounted TURZX 3.5")
brightness = 60               # normal, percent
brightness_dim = 10           # idle screen
blink_high = 100              # attention pulse
blink_low = 35
idle_timeout = 900            # s without live sessions -> idle screen
blink_resume_idle = 60        # blinking stops on keyboard/mouse input; resumes after this many s idle
blink_limit = 600             # s of attention after which pulsing stops (highlight stays)
session_idle_threshold = 1800 # s in YOUR TURN before a session counts as idle
recent_max = 5
show_cost = true
privacy = false               # show project names instead of session titles
```

## Rollback

```sh
systemctl --user disable --now claude-turzx
claude-turzx uninstall-hooks   # also restores the original status line command
sudo rm /etc/udev/rules.d/60-turzx.rules && sudo udevadm control --reload
cargo uninstall claude-turzx
```

## Development

The pre-commit hooks (run with `uvx pre-commit`, or install it with `uv tool install pre-commit`) need two cargo
plugins, pinned to these versions:

```sh
cargo install --locked cargo-deny@0.22.3 cargo-about@0.9.3
```

```sh
cargo test --workspace --locked
UPDATE_GOLDEN=1 cargo test -p claude-turzx --test render   # after intentional visual changes
uvx pre-commit run --all-files   # fmt, clippy, licence allowlist, notices, crate graph
scripts/notices.sh             # regenerate THIRD-PARTY-NOTICES.txt after dependency changes
```

The workspace has two crates: `turzx` (generic screen library: rev-A serial driver, canvas, text, dirty rects;
no Claude code) and `claude-turzx` (the app). `scripts/check-crate-graph.sh` keeps `turzx` free of app dependencies.

## Disclaimer

This is an independent, unofficial open-source project. It is not affiliated with, endorsed, sponsored or
approved by Huizhou Turing Intelligent Display Technology Co., Ltd., the maker of the TURZX / Turing Smart Screen
products (turzx.com), or by any of its parents, subsidiaries, affiliates or distributors.

"TURZX" is a trademark of Huizhou Turing Intelligent Display Technology Co., Ltd. "Turing", "Turing Smart Screen",
"UsbMonitor" and other product names used here may be trademarks of their respective owners. They are used only to
describe the hardware this software works with (nominative use), and their use implies no affiliation or
endorsement. The project name refers to the compatible device and is not a claim to any trademark.

Likewise, this project is not affiliated with, endorsed, sponsored or approved by Anthropic, PBC or any of its
affiliates. "Claude", "Claude Code" and "Anthropic" are trademarks of Anthropic, PBC and are used only to describe the
software whose activity this tool displays. The tool reads Claude Code's local files and uses its documented hook
and status line interfaces; it does not modify Claude Code. The pixel mascot is Anthropic artwork, is not covered by
this project's licence and is not licensed by Anthropic to this project (see `NOTICE`).

The serial-protocol driver is an independent, clean-room implementation written for interoperability. It contains
no code, firmware or software from the manufacturer and does not modify the device firmware.

The software is provided "as is", without warranty of any kind (see `LICENSE`). Using it with your device is at
your own risk; it is not supported by the manufacturer and may affect your warranty.

## Licence

Apache-2.0, see `LICENSE` and `NOTICE`. The bundled fonts are Inter and JetBrains Mono under the SIL OFL 1.1
(`crates/claude-turzx/assets/fonts/`); `THIRD-PARTY-NOTICES.txt` lists them together with the licences of all Rust
dependencies. The idle-screen mascot is Claude Code artwork and is not covered by the licence (see `NOTICE`).
