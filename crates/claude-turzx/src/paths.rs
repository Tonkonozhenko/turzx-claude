//! Default file locations (XDG base directories).

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home().join(fallback),
    }
}

/// `$XDG_STATE_HOME/claude-turzx` (default `~/.local/state/claude-turzx`).
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("claude-turzx")
}

/// Hook event log written by `claude-turzx hook`.
pub fn events_file() -> PathBuf {
    state_dir().join("events.jsonl")
}

/// Plan-limit usage saved by `claude-turzx statusline`.
pub fn limits_file() -> PathBuf {
    state_dir().join("limits.json")
}

/// Per-session selected model (`<session_id>.json`) saved by `claude-turzx statusline`.
pub fn models_dir() -> PathBuf {
    state_dir().join("models")
}

/// `$XDG_CONFIG_HOME/claude-turzx/config.toml`.
pub fn config_file() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
        .join("claude-turzx")
        .join("config.toml")
}

pub fn claude_dir() -> PathBuf {
    home().join(".claude")
}

/// Expand a leading `~/`.
pub fn expand_user(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if p == "~" => home(),
        None => PathBuf::from(p),
    }
}
