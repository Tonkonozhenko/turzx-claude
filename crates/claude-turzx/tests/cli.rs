//! Subprocess tests for the commands Claude Code runs: `hook` and `statusline`.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn run(args: &[&str], stdin: &[u8], state: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-turzx"))
        .args(args)
        .env("XDG_STATE_HOME", state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn hook_appends_event_without_text() {
    let dir = tempfile::tempdir().unwrap();
    let payload = br#"{"session_id":"s1","hook_event_name":"Notification","notification_type":"permission_prompt",
                       "message":"Claude needs your permission to run SECRET","transcript_path":"/x"}"#;
    let out = run(&["hook"], payload, dir.path());
    assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty());
    let path = dir.path().join("claude-turzx/events.jsonl");
    let text = std::fs::read_to_string(&path).unwrap();
    let ev: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(
        (ev["session_id"].as_str(), ev["notification_type"].as_str()),
        (Some("s1"), Some("permission_prompt"))
    );
    assert!(!text.contains("SECRET"));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn hook_exits_zero_on_garbage() {
    let dir = tempfile::tempdir().unwrap();
    for junk in [
        &b""[..],
        b"not json",
        b"[1,2]",
        br#"{"session_id": 5}"#,
        &[0xff, 0xfe],
    ] {
        let out = run(&["hook"], junk, dir.path());
        assert!(out.status.success() && out.stdout.is_empty());
    }
    assert!(!dir.path().join("claude-turzx/events.jsonl").exists());
}

#[test]
fn hook_process_is_fast() {
    let dir = tempfile::tempdir().unwrap();
    let payload = br#"{"session_id":"s","hook_event_name":"Stop"}"#;
    let best = (0..5)
        .map(|_| {
            let t = Instant::now();
            assert!(run(&["hook"], payload, dir.path()).status.success());
            t.elapsed()
        })
        .min()
        .unwrap();
    // process start included; debug builds are slower than release, so allow some headroom there
    let limit = if cfg!(debug_assertions) { 20 } else { 5 };
    assert!(best < Duration::from_millis(limit), "{best:?}");
}

#[test]
fn statusline_wrap_passes_output_and_status_through() {
    let dir = tempfile::tempdir().unwrap();
    let input = br#"{"rate_limits":{"five_hour":{"used_percentage":42,"resets_at":2000000000}},"cwd":"/p"}"#;
    let out = run(&["statusline", "--wrap", "cat; exit 3"], input, dir.path());
    assert_eq!(out.stdout, input);
    assert_eq!(out.status.code(), Some(3));
    let limits: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.path().join("claude-turzx/limits.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(limits["five_hour"]["used_percentage"], 42.0);

    let bare = run(&["statusline"], b"garbage", dir.path());
    assert!(bare.status.success() && bare.stdout.is_empty());
}

#[test]
fn statusline_model_write_error_keeps_status() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("claude-turzx")).unwrap();
    std::fs::write(dir.path().join("claude-turzx/models"), b"not a dir").unwrap();
    let input = br#"{"session_id":"s1","model":{"id":"claude-opus-5-5"}}"#;
    let out = run(&["statusline", "--wrap", "cat; exit 3"], input, dir.path());
    assert_eq!(out.stdout, input);
    assert_eq!(out.status.code(), Some(3));
}
