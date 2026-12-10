//! `turzx-claude statusline [--wrap '<cmd>']`: a status line wrapper that records plan usage.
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

/// Write `limits` atomically (temp file + rename).
pub fn save_limits(limits: &Value, path: &Path) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(limits)?)?;
    std::fs::rename(&tmp, path)
}

/// The whole command; `args` are the arguments after `statusline`.
pub fn main(args: &[String]) -> i32 {
    let inner = match args {
        [flag, cmd, ..] if flag == "--wrap" => Some(cmd.as_str()),
        _ => None,
    };
    let mut data = Vec::new();
    let _ = std::io::stdin().take(MAX_INPUT).read_to_end(&mut data);
    if let Ok(payload) = serde_json::from_slice::<Value>(&data)
        && let Some(limits) = extract_limits(&payload, crate::input::wall_clock())
    {
        let _ = save_limits(&limits, &crate::paths::limits_file());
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
}
