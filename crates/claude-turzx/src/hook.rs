//! `claude-turzx hook`: the Claude Code hook command that records session events.
//!
//! Registered for Notification, Stop, UserPromptSubmit, PreToolUse, PermissionRequest,
//! SessionStart and SessionEnd. Reads the hook JSON from stdin and appends one compact line
//! to the event log. It never prints, never blocks and always exits 0, so it cannot affect
//! Claude Code. Only ids, event names, notification types and tool names are recorded: no
//! prompt or tool input text.

use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use serde_json::{Map, Value, json};

const MAX_INPUT: u64 = 1_000_000;
const MAX_FIELD: usize = 200;

/// The event line for a hook payload, or `None` when it lacks a session id or event name.
pub fn build_event(payload: &Value, now: f64) -> Option<Value> {
    let sid = payload.get("session_id")?.as_str()?;
    let event = payload.get("hook_event_name")?.as_str()?;
    let mut out = Map::new();
    out.insert("ts".into(), json!((now * 1000.0).round() / 1000.0));
    out.insert("session_id".into(), sid.into());
    out.insert("event".into(), event.into());
    for (src, dst) in [
        ("notification_type", "notification_type"),
        ("tool_name", "tool"),
        ("reason", "reason"),
    ] {
        if let Some(v) = payload
            .get(src)
            .and_then(Value::as_str)
            .filter(|v| v.chars().count() <= MAX_FIELD)
        {
            out.insert(dst.into(), v.into());
        }
    }
    Some(Value::Object(out))
}

/// Append `event` with one `O_APPEND` write, so concurrent hooks never interleave lines.
pub fn append_event(event: &Value, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?
        .write_all(&line)
}

/// The whole command. Errors are swallowed: a hook must never fail Claude Code.
pub fn main() -> i32 {
    let mut data = Vec::new();
    if std::io::stdin()
        .take(MAX_INPUT)
        .read_to_end(&mut data)
        .is_ok()
        && let Ok(payload) = serde_json::from_slice::<Value>(&data)
        && let Some(event) = build_event(&payload, crate::input::wall_clock())
    {
        let _ = append_event(&event, &crate::paths::events_file());
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_ids_and_names() {
        let p = json!({"session_id": "s1", "hook_event_name": "PreToolUse", "tool_name": "Bash",
                       "tool_input": {"command": "SECRET"}, "reason": "x".repeat(201)});
        let ev = build_event(&p, 12.34567).unwrap();
        assert_eq!(
            ev,
            json!({"ts": 12.346, "session_id": "s1", "event": "PreToolUse", "tool": "Bash"})
        );
        assert_eq!(
            serde_json::to_string(&ev).unwrap(),
            r#"{"ts":12.346,"session_id":"s1","event":"PreToolUse","tool":"Bash"}"#
        );
        assert_eq!(
            build_event(&json!({"session_id": 5, "hook_event_name": "Stop"}), 0.0),
            None
        );
        assert_eq!(build_event(&json!([1, 2]), 0.0), None);
    }
}
