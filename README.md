# turzx

`turzx-claude` shows Claude Code activity on a Turing / TURZX "UsbMonitor" 3.5" USB IPS screen
(USB `1a86:5722`, serial `USB35INCHIPSV2`). It shows:

- live sessions, attention first
- **PERMISSION** / **YOUR TURN** states, which make the screen blink
- recent sessions
- today's tokens, estimated cost and lines changed

When nothing is running it switches to a dimmed clock.

Design reference: [Figma](https://www.figma.com/design/2qQldwLmhxtjOeRBpfvB2X). To preview the screens without
hardware, run `turzx-claude render --demo -o out/`.

## How it works

| Source | What it gives |
| --- | --- |
| `~/.claude/sessions/<pid>.json` | live sessions, busy/idle |
| hook events → `~/.local/state/turzx/events.jsonl` | permission prompt, turn finished, prompt submitted |
| `~/.claude/projects/*/<session>.jsonl` | titles, model, token usage, lines edited |
| status line input → `~/.local/state/turzx/limits.json` | plan usage: 5-hour session % and weekly % (Pro/Max/Ultra) |
| keyboard/mouse idle time (Wayland `ext-idle-notify`, macOS `HIDIdleTime`) | stop blinking when you start typing |

Nothing leaves the machine. Prompt and response text is never read into the display or logs; only titles and
numbers are. Cost is an API-equivalent estimate from per-message token usage. The exact figure replaces it when a
session ends.

## Install

Needs a Rust toolchain (`rustup`; the pinned version in `rust-toolchain.toml` is fetched automatically).

```sh
git clone <repo> ~/projects/turzx && cd ~/projects/turzx
cargo install --locked --path crates/turzx-claude   # -> ~/.cargo/bin/turzx-claude

# 1. device access without the dialout group (+ stable /dev/turzx, ModemManager ignore)
sudo cp contrib/60-turzx.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=tty
# replug the screen, then check:
ls -l /dev/turzx

# 2. Claude Code hooks + status line wrapper for plan usage
#    (backs up ~/.claude/settings.json first; idempotent; --no-statusline to skip the wrapper)
turzx-claude install-hooks

# 3. service
mkdir -p ~/.config/systemd/user
cp contrib/turzx.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now turzx
journalctl --user -u turzx -f
```


## Commands

```sh
turzx-claude status [--json]           # current snapshot in the terminal
turzx-claude run [--simulate out.png]  # foreground daemon (simulate = no hardware); -v for debug logs
turzx-claude render --demo -o out/     # PNGs of the reference screens
turzx-claude install-hooks | uninstall-hooks
cargo run -p turzx --example smoke -- [/dev/turzx] [--flip]   # hardware check: colours + brightness pulse
```

`turzx-claude hook` and `turzx-claude statusline --wrap '<cmd>'` are what Claude Code runs; `install-hooks` sets
them up.

## Configuration

`~/.config/turzx/config.toml`. Every key is optional; the defaults are shown:

```toml
port = "AUTO"                 # or "/dev/turzx", "/dev/ttyACM0"
flip = false                  # true = rotate 180° (depends on how the screen is mounted)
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
systemctl --user disable --now turzx
turzx-claude uninstall-hooks   # also restores the original status line command
sudo rm /etc/udev/rules.d/60-turzx.rules && sudo udevadm control --reload
cargo uninstall turzx-claude
```

## Development

The pre-commit hooks (run with `uvx pre-commit`, or install it with `uv tool install pre-commit`) need two cargo
plugins, pinned to these versions:

```sh
cargo install --locked cargo-deny@0.22.3 cargo-about@0.9.3
```

```sh
cargo test --workspace --locked
UPDATE_GOLDEN=1 cargo test -p turzx-claude --test render   # after intentional visual changes
uvx pre-commit run --all-files   # fmt, clippy, licence allowlist, notices, crate graph
scripts/notices.sh             # regenerate THIRD-PARTY-NOTICES.txt after dependency changes
```

The workspace has two crates: `turzx` (generic screen library: rev-A serial driver, canvas, text, dirty rects;
no Claude code) and `turzx-claude` (the app). `scripts/check-crate-graph.sh` keeps `turzx` free of app dependencies.

## Licence

Apache-2.0, see `LICENSE` and `NOTICE`. The bundled fonts are Inter and JetBrains Mono under the SIL OFL 1.1
(`crates/turzx-claude/assets/fonts/`); `THIRD-PARTY-NOTICES.txt` lists them together with the licences of all Rust
dependencies. The idle-screen mascot is Claude Code artwork and is not covered by the licence (see `NOTICE`).
