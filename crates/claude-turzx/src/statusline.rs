//! `claude-turzx statusline [--wrap '<cmd>']`: a status line wrapper that records plan usage.
//!
//! Claude Code pipes a JSON blob to the status line command on every refresh; for subscribers
//! it contains `rate_limits.five_hour` / `seven_day` (`used_percentage` 0..100, `resets_at`
//! epoch seconds). This wrapper saves just those numbers to `limits.json`, then runs the user's
//! original status line command with the same input and passes its output and exit status
//! through. Recording errors never fail the status line.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

const MAX_INPUT: u64 = 4_000_000;
const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];

/// The `limits.json` content for a status line payload, or `None` without usable windows.
pub fn extract_limits(payload: &Value, now: f64) -> Option<Value> {
    let limits = payload.get("rate_limits")?.as_object()?;
    let mut out = Map::new();
    out.insert("ts".into(), json!((now * 1000.0).round() / 1000.0));
    for name in WINDOWS {
        let Some(w) = limits.get(name).and_then(Value::as_object) else {
            continue;
        };
        let Some(used) = w.get("used_percentage").and_then(Value::as_f64) else {
            continue;
        };
        let reset = w.get("resets_at").and_then(Value::as_f64);
        out.insert(
            name.into(),
            json!({"used_percentage": used, "resets_at": reset}),
        );
    }
    (out.len() > 1).then_some(Value::Object(out))
}

/// Write `value` atomically (temp file + rename).
pub fn save_json(value: &Value, path: &Path) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, path)
}

/// A session id safe to use as a file name.
pub fn safe_session_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Record the session's selected model in `dir/<session_id>.json` as `{"model", "since"}`.
///
/// Writes only when the model differs from the recorded one, so `since` keeps the time the
/// selection was first seen. Skips unsafe session ids and models that are not concrete ids.
pub fn record_model(payload: &Value, dir: &Path, now: f64) -> std::io::Result<()> {
    let sid = payload.get("session_id").and_then(Value::as_str);
    let model = payload
        .get("model")
        .and_then(|m| m.get("id"))
        .and_then(Value::as_str);
    let (Some(sid), Some(model)) = (sid, model) else {
        return Ok(());
    };
    if !safe_session_id(sid) || !model.starts_with("claude-") {
        return Ok(());
    }
    let path = dir.join(format!("{sid}.json"));
    let recorded = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    if recorded
        .as_ref()
        .and_then(|r| r.get("model"))
        .and_then(Value::as_str)
        == Some(model)
    {
        return Ok(());
    }
    let since = (now * 1000.0).round() / 1000.0;
    save_json(&json!({"model": model, "since": since}), &path)
}

/// The whole command; `args` are the arguments after `statusline`.
pub fn main(args: &[String]) -> i32 {
    let inner = match args {
        [flag, cmd, ..] if flag == "--wrap" => Some(cmd.as_str()),
        _ => None,
    };
    let mut data = Vec::new();
    let _ = std::io::stdin().take(MAX_INPUT).read_to_end(&mut data);
    if let Ok(payload) = serde_json::from_slice::<Value>(&data) {
        let now = crate::input::wall_clock();
        if let Some(limits) = extract_limits(&payload, now) {
            let _ = save_json(&limits, &crate::paths::limits_file());
        }
        let _ = record_model(&payload, &crate::paths::models_dir(), now);
    }
    let Some(inner) = inner else { return 0 };
    let child = Command::new("sh")
        .arg("-c")
        .arg(inner)
        .stdin(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else { return 127 };
    if let Some(mut stdin) = child.stdin.take() {
        // the inner command may exit without reading its input
        let _ = stdin.write_all(&data);
    }
    child.wait().ok().and_then(|s| s.code()).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_windows() {
        let p = json!({"rate_limits": {"five_hour": {"used_percentage": 42, "resets_at": 1000},
                                       "seven_day": {"used_percentage": "x"}}, "cwd": "/secret"});
        assert_eq!(
            extract_limits(&p, 5.0),
            Some(json!({"ts": 5.0, "five_hour": {"used_percentage": 42.0, "resets_at": 1000.0}}))
        );
        assert_eq!(extract_limits(&json!({"rate_limits": {}}), 5.0), None);
        assert_eq!(extract_limits(&json!(null), 5.0), None);
    }

    #[test]
    fn records_selected_model_only_on_change() {
        let d = tempfile::tempdir().unwrap();
        let read = |sid: &str| -> Option<Value> {
            let b = std::fs::read(d.path().join(format!("{sid}.json"))).ok()?;
            serde_json::from_slice(&b).ok()
        };
        let p = |sid: &str, model: &str| {
            let v = json!({"session_id": sid, "model": {"id": model, "display_name": "x"},
                           "cwd": "/secret"});
            v
        };
        record_model(&p("s-1", "claude-opus-5-5"), d.path(), 10.0).unwrap();
        assert_eq!(
            read("s-1"),
            Some(json!({"model": "claude-opus-5-5", "since": 10.0}))
        );
        record_model(&p("s-1", "claude-opus-5-5"), d.path(), 20.0).unwrap();
        assert_eq!(read("s-1").unwrap()["since"], 10.0);
        record_model(&p("s-1", "claude-sonnet-5-5"), d.path(), 30.0).unwrap();
        assert_eq!(
            read("s-1"),
            Some(json!({"model": "claude-sonnet-5-5", "since": 30.0}))
        );

        record_model(&p("../evil", "claude-opus-5-5"), d.path(), 40.0).unwrap();
        record_model(&p("s-2", "opusplan"), d.path(), 40.0).unwrap();
        record_model(&json!({"session_id": "s-3"}), d.path(), 40.0).unwrap();
        let names: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["s-1.json"]);
    }
}
