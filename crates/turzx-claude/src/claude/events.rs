//! Tail the hook event log written by `turzx-claude hook`.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{num, s};

pub const MAX_LOG_BYTES: u64 = 2_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct HookEvent {
    pub ts: f64,
    pub session_id: String,
    pub event: String,
    pub notification_type: Option<String>,
    pub tool: Option<String>,
}

impl HookEvent {
    pub fn new(ts: f64, session_id: &str, event: &str) -> HookEvent {
        HookEvent {
            ts,
            session_id: session_id.into(),
            event: event.into(),
            notification_type: None,
            tool: None,
        }
    }
}

pub fn parse_event(raw: &[u8]) -> Option<HookEvent> {
    let d: Value = serde_json::from_slice(raw).ok()?;
    Some(HookEvent {
        ts: num(&d, "ts")?,
        session_id: s(&d, "session_id")?.to_string(),
        event: s(&d, "event")?.to_string(),
        notification_type: s(&d, "notification_type").map(str::to_string),
        tool: s(&d, "tool").map(str::to_string),
    })
}

/// Reads events appended to the log since the previous call.
///
/// Handles the file being created later, truncated or replaced (rotation).
#[derive(Debug)]
pub struct EventTail {
    pub path: PathBuf,
    inode: Option<u64>,
    offset: u64,
    partial: Vec<u8>,
}

impl EventTail {
    /// Start at the end of the existing log, or at its beginning with `from_start`.
    pub fn new(path: impl Into<PathBuf>, from_start: bool) -> EventTail {
        let path = path.into();
        let mut t = EventTail {
            path,
            inode: None,
            offset: 0,
            partial: Vec::new(),
        };
        if !from_start && let Ok(m) = fs::metadata(&t.path) {
            t.inode = Some(m.ino());
            t.offset = m.len();
        }
        t
    }

    /// The log grew, shrank or was replaced since the last [`EventTail::read`] (one `stat`).
    pub fn has_new(&self) -> bool {
        fs::metadata(&self.path)
            .is_ok_and(|m| Some(m.ino()) != self.inode || m.len() != self.offset)
    }

    pub fn read(&mut self) -> Vec<HookEvent> {
        let Ok(m) = fs::metadata(&self.path) else {
            return Vec::new();
        };
        if Some(m.ino()) != self.inode || m.len() < self.offset {
            self.inode = Some(m.ino());
            self.offset = 0;
            self.partial.clear();
        }
        if m.len() == self.offset {
            return Vec::new();
        }
        let mut chunk = Vec::new();
        let ok = fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset))?;
            f.take(m.len() - self.offset).read_to_end(&mut chunk)
        });
        if ok.is_err() {
            return Vec::new();
        }
        self.offset += chunk.len() as u64;
        let mut data = std::mem::take(&mut self.partial);
        data.extend_from_slice(&chunk);
        let Some(end) = data.iter().rposition(|&b| b == b'\n') else {
            self.partial = data;
            return Vec::new();
        };
        self.partial = data[end + 1..].to_vec();
        data[..end]
            .split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .filter_map(|l| {
                let ev = parse_event(l);
                if ev.is_none() {
                    log::debug!("skip malformed hook event line");
                }
                ev
            })
            .collect()
    }
}

/// Keep the event log bounded: move it aside when it grows past `limit`.
pub fn rotate_if_large(path: &Path, limit: u64) {
    if fs::metadata(path).is_ok_and(|m| m.len() > limit) {
        let _ = fs::rename(path, path.with_extension("jsonl.1"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn tail_reads_new_events_and_handles_rotation() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("events.jsonl");
        let mut tail = EventTail::new(&path, false);
        assert!(tail.read().is_empty());
        fs::write(
            &path,
            "{\"ts\":1,\"session_id\":\"a\",\"event\":\"Stop\"}\n{\"ts\":2,\"session_id\"",
        )
        .unwrap();
        let ids: Vec<String> = tail.read().into_iter().map(|e| e.session_id).collect();
        assert_eq!(ids, ["a"]);
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b":\"b\",\"event\":\"UserPromptSubmit\"}\nnot-json\n")
            .unwrap();
        let got: Vec<(String, String)> = tail
            .read()
            .into_iter()
            .map(|e| (e.session_id, e.event))
            .collect();
        assert_eq!(got, [("b".to_string(), "UserPromptSubmit".to_string())]);

        rotate_if_large(&path, 10);
        assert!(!path.exists());
        assert!(d.path().join("events.jsonl.1").exists());
        fs::write(
            &path,
            "{\"ts\":3,\"session_id\":\"c\",\"event\":\"Stop\"}\n",
        )
        .unwrap();
        let ids: Vec<String> = tail.read().into_iter().map(|e| e.session_id).collect();
        assert_eq!(ids, ["c"]);
    }

    #[test]
    fn has_new_detects_appends_and_rotation() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("events.jsonl");
        let mut tail = EventTail::new(&path, false);
        assert!(!tail.has_new()); // no file yet
        fs::write(
            &path,
            "{\"ts\":1,\"session_id\":\"a\",\"event\":\"Stop\"}\n",
        )
        .unwrap();
        assert!(tail.has_new());
        tail.read();
        assert!(!tail.has_new());
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"ts\":2,\"session_id\":\"a\",\"event\":\"Stop\"}\n")
            .unwrap();
        assert!(tail.has_new());
        tail.read();
        rotate_if_large(&path, 10);
        fs::write(
            &path,
            "{\"ts\":3,\"session_id\":\"c\",\"event\":\"Stop\"}\n",
        )
        .unwrap();
        assert!(tail.has_new());
    }

    #[test]
    fn tail_skips_history_by_default() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("events.jsonl");
        fs::write(
            &path,
            "{\"ts\":1,\"session_id\":\"old\",\"event\":\"Stop\"}\n",
        )
        .unwrap();
        assert!(EventTail::new(&path, false).read().is_empty());
        assert_eq!(EventTail::new(&path, true).read().len(), 1);
    }

    #[test]
    fn parse_rejects_wrong_types() {
        assert!(parse_event(b"{\"ts\":\"1\",\"session_id\":\"a\",\"event\":\"Stop\"}").is_none());
        assert!(parse_event(b"[1]").is_none());
        let e = parse_event(b"{\"ts\":1,\"session_id\":\"a\",\"event\":\"Notification\",\"notification_type\":\"idle_prompt\"}").unwrap();
        assert_eq!(e.notification_type.as_deref(), Some("idle_prompt"));
    }
}
