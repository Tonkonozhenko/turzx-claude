//! Incremental reader for transcripts (`~/.claude/projects/*/<session>.jsonl`).
//!
//! Only metadata is extracted: titles, timestamps, model ids, token usage and line counts of
//! file edits. Message text is parsed line by line and dropped at once.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::pricing::message_cost;
use super::{count, int, num, s};

/// Cheap pre-filter: only lines containing one of these are JSON-decoded.
const INTERESTING: [&[u8]; 8] = [
    b"\"atis-latch\"",
    b"\"bridge-session\"",
    b"task-notification",
    b"\"assistant\"",
    b"\"ai-title\"",
    b"\"custom-title\"",
    b"\"cost-state\"",
    b"\"toolUseResult\"",
];

/// The task id of a `<task-notification>` message Claude Code injects when a background task ends.
fn task_notification_id(text: &str) -> Option<&str> {
    let body = text.trim_start().strip_prefix("<task-notification>")?;
    let start = body.find("<task-id>")? + "<task-id>".len();
    let len = body[start..].find("</task-id>")?;
    Some(body[start..start + len].trim())
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[derive(Debug, Clone, PartialEq)]
pub struct MessageUsage {
    pub ts: f64,
    pub model: Option<String>,
    /// Uncached input + cache writes (cache reads excluded).
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LineChange {
    pub ts: f64,
    pub added: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CostState {
    pub cost_usd: f64,
    pub lines_added: u64,
    pub lines_removed: u64,
    /// Epoch seconds.
    pub start_time: Option<f64>,
    /// Seconds.
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct TranscriptInfo {
    pub path: PathBuf,
    pub offset: u64,
    pub ai_title: Option<String>,
    pub custom_title: Option<String>,
    pub cwd: Option<String>,
    pub first_ts: Option<f64>,
    pub last_ts: Option<f64>,
    pub last_assistant_ts: Option<f64>,
    pub model: Option<String>,
    /// Model and timestamp of the newest main-thread reply (no subagent, no `<synthetic>`).
    pub last_model: Option<(String, f64)>,
    pub cost_state: Option<CostState>,
    pub messages: HashMap<String, MessageUsage>,
    pub line_changes: Vec<LineChange>,
    /// Background tasks started (`toolUseResult.backgroundTaskId`) and not yet reported done, with start time.
    pub bg_tasks: HashMap<String, f64>,
    /// Remote Control is connected: the latest `bridge-session` record has a non-empty id.
    /// The id itself is never kept.
    pub remote: bool,
    /// Claude Code enrolled the session in a server-side experiment: the latest `atis-latch`
    /// record has a non-empty `atis`. The value itself is never kept.
    pub experiment: bool,
    partial: Vec<u8>,
}

impl TranscriptInfo {
    pub fn new(path: impl Into<PathBuf>) -> TranscriptInfo {
        TranscriptInfo {
            path: path.into(),
            ..TranscriptInfo::default()
        }
    }

    pub fn title(&self) -> Option<&str> {
        self.custom_title.as_deref().or(self.ai_title.as_deref())
    }

    pub fn cost(&self) -> f64 {
        match &self.cost_state {
            Some(cs) => cs.cost_usd,
            None => self.messages.values().map(|m| m.cost_usd).sum(),
        }
    }

    pub fn lines(&self) -> (u64, u64) {
        match &self.cost_state {
            Some(cs) => (cs.lines_added, cs.lines_removed),
            None => (
                self.line_changes.iter().map(|c| c.added).sum(),
                self.line_changes.iter().map(|c| c.removed).sum(),
            ),
        }
    }

    pub fn tokens(&self) -> (u64, u64) {
        (
            self.messages.values().map(|m| m.input_tokens).sum(),
            self.messages.values().map(|m| m.output_tokens).sum(),
        )
    }

    /// Read lines appended since the last call. Returns true if anything was read.
    pub fn update(&mut self) -> bool {
        let Ok(size) = fs::metadata(&self.path).map(|m| m.len()) else {
            return false;
        };
        if size < self.offset {
            // truncated or rewritten: start over
            *self = TranscriptInfo::new(std::mem::take(&mut self.path));
        }
        if size == self.offset {
            return false;
        }
        let mut chunk = Vec::with_capacity((size - self.offset) as usize);
        let read = fs::File::open(&self.path).and_then(|mut f| {
            f.seek(SeekFrom::Start(self.offset))?;
            f.take(size - self.offset).read_to_end(&mut chunk)
        });
        if read.is_err() {
            return false;
        }
        self.offset += chunk.len() as u64;
        let mut data = std::mem::take(&mut self.partial);
        data.extend_from_slice(&chunk);
        let complete = match data.iter().rposition(|&b| b == b'\n') {
            Some(i) => {
                self.partial = data[i + 1..].to_vec();
                &data[..i]
            }
            None => {
                self.partial = data;
                return true;
            }
        };
        for raw in complete.split(|&b| b == b'\n') {
            if !raw.is_empty() && INTERESTING.iter().any(|k| contains(raw, k)) {
                self.ingest(raw);
            }
        }
        true
    }

    fn ingest(&mut self, raw: &[u8]) {
        let Ok(rec) = serde_json::from_slice::<Value>(raw) else {
            log::debug!("skip malformed transcript line in {}", self.path.display());
            return;
        };
        if !rec.is_object() {
            return;
        }
        let ts = rec
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_ts);
        if let Some(t) = ts {
            self.first_ts = Some(self.first_ts.map_or(t, |f| f.min(t)));
            self.last_ts = Some(self.last_ts.map_or(t, |l| l.max(t)));
        }
        if self.cwd.is_none()
            && let Some(cwd) = s(&rec, "cwd")
        {
            self.cwd = Some(cwd.to_string());
        }
        match s(&rec, "type") {
            Some("assistant") => self.assistant(&rec, ts),
            Some("ai-title") => {
                if let Some(t) = s(&rec, "aiTitle").map(str::trim).filter(|t| !t.is_empty()) {
                    self.ai_title = Some(t.to_string());
                }
            }
            Some("custom-title") => {
                if let Some(t) = s(&rec, "customTitle")
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                {
                    self.custom_title = Some(t.to_string());
                }
            }
            Some("cost-state") => self.cost_state_record(&rec),
            Some("atis-latch") => {
                self.experiment = s(&rec, "atis").is_some_and(|a| !a.is_empty());
            }
            Some("bridge-session") => {
                self.remote = s(&rec, "bridgeSessionId").is_some_and(|id| !id.is_empty());
            }
            Some("user") => {
                if let (Some(res), Some(t)) =
                    (rec.get("toolUseResult").filter(|v| v.is_object()), ts)
                {
                    self.tool_result(res, t);
                    if let Some(id) = s(res, "backgroundTaskId") {
                        self.bg_tasks.insert(id.to_string(), t);
                    }
                }
                if let Some(id) = rec
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .and_then(Value::as_str)
                    .and_then(task_notification_id)
                {
                    self.bg_tasks.remove(id);
                }
            }
            _ => {}
        }
    }

    fn assistant(&mut self, rec: &Value, ts: Option<f64>) {
        let (Some(msg), Some(ts)) = (rec.get("message").filter(|m| m.is_object()), ts) else {
            return;
        };
        let model = s(msg, "model").map(str::to_string);
        let sidechain = rec.get("isSidechain").and_then(Value::as_bool) == Some(true);
        if let Some(m) = model
            .as_deref()
            .filter(|m| !sidechain && !m.is_empty() && *m != "<synthetic>")
        {
            self.model = Some(m.to_string());
            if self.last_model.as_ref().is_none_or(|(_, t)| ts >= *t) {
                self.last_model = Some((m.to_string(), ts));
            }
        }
        self.last_assistant_ts = Some(self.last_assistant_ts.map_or(ts, |l| l.max(ts)));
        let (Some(usage), Some(mid)) = (msg.get("usage").filter(|u| u.is_object()), s(msg, "id"))
        else {
            return;
        };
        // streamed records repeat the same message id; keep the latest numbers
        let first_ts = self.messages.get(mid).map_or(ts, |prev| prev.ts);
        let m = MessageUsage {
            ts: first_ts,
            input_tokens: count(usage, "input_tokens")
                + count(usage, "cache_creation_input_tokens"),
            output_tokens: count(usage, "output_tokens"),
            cost_usd: message_cost(model.as_deref(), usage),
            model,
        };
        self.messages.insert(mid.to_string(), m);
    }

    fn cost_state_record(&mut self, rec: &Value) {
        let Some(cost) = num(rec, "totalCostUSD") else {
            return;
        };
        let lines = |k: &str| int(rec, k).filter(|n| *n >= 0).map_or(0, |n| n as u64);
        self.cost_state = Some(CostState {
            cost_usd: cost,
            lines_added: lines("totalLinesAdded"),
            lines_removed: lines("totalLinesRemoved"),
            start_time: num(rec, "startTime").map(|x| x / 1000.0),
            duration: num(rec, "totalDuration").map(|x| x / 1000.0),
        });
    }

    fn tool_result(&mut self, res: &Value, ts: f64) {
        let (mut added, mut removed) = (0u64, 0u64);
        match res
            .get("structuredPatch")
            .and_then(Value::as_array)
            .filter(|p| !p.is_empty())
        {
            Some(patch) => {
                for line in patch
                    .iter()
                    .filter_map(|h| h.get("lines")?.as_array())
                    .flatten()
                {
                    match line.as_str() {
                        Some(l) if l.starts_with('+') => added += 1,
                        Some(l) if l.starts_with('-') => removed += 1,
                        _ => {}
                    }
                }
            }
            None => {
                if s(res, "type") == Some("create")
                    && let Some(content) = s(res, "content")
                {
                    let newlines = content.matches('\n').count() as u64;
                    added = newlines + u64::from(!content.is_empty() && !content.ends_with('\n'));
                }
            }
        }
        if added > 0 || removed > 0 {
            self.line_changes.push(LineChange { ts, added, removed });
        }
    }
}

/// ISO-8601 timestamp (`Z`, offset, or naive local) to epoch seconds.
pub fn parse_ts(v: &str) -> Option<f64> {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(v) {
        return Some(dt.timestamp_micros() as f64 / 1e6);
    }
    let naive = chrono::NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    let local = naive.and_local_timezone(chrono::Local).earliest()?;
    Some(local.timestamp_micros() as f64 / 1e6)
}

/// Locates and incrementally reads transcripts by session id.
#[derive(Debug)]
pub struct TranscriptIndex {
    pub projects_dir: PathBuf,
    by_session: HashMap<String, TranscriptInfo>,
}

impl TranscriptIndex {
    pub fn new(projects_dir: impl Into<PathBuf>) -> TranscriptIndex {
        TranscriptIndex {
            projects_dir: projects_dir.into(),
            by_session: HashMap::new(),
        }
    }

    fn project_dirs(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.projects_dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Most recently modified `*/<session_id>.jsonl`.
    pub fn find(&self, session_id: &str) -> Option<PathBuf> {
        let name = format!("{session_id}.jsonl");
        self.project_dirs()
            .into_iter()
            .map(|d| d.join(&name))
            .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
            .max_by_key(|(m, _)| *m)
            .map(|(_, p)| p)
    }

    pub fn get(&mut self, session_id: &str) -> Option<&TranscriptInfo> {
        if !self.by_session.contains_key(session_id) {
            let path = self.find(session_id)?;
            self.by_session
                .insert(session_id.to_string(), TranscriptInfo::new(path));
        }
        let info = self.by_session.get_mut(session_id)?;
        info.update();
        Some(info)
    }

    /// All transcripts modified at or after `since` (epoch seconds), updated.
    pub fn all_since(&mut self, since: f64) -> Vec<(String, &TranscriptInfo)> {
        let mut ids = Vec::new();
        for dir in self.project_dirs() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for p in rd.filter_map(|e| e.ok().map(|e| e.path())) {
                if p.extension().is_none_or(|x| x != "jsonl") {
                    continue;
                }
                let Some(mtime) = mtime(&p) else { continue };
                if mtime < since {
                    continue;
                }
                let Some(sid) = p.file_stem().and_then(|s| s.to_str()).map(str::to_string) else {
                    continue;
                };
                let info = self
                    .by_session
                    .entry(sid.clone())
                    .or_insert_with(|| TranscriptInfo::new(&p));
                if info.path != p {
                    *info = TranscriptInfo::new(&p);
                }
                info.update();
                ids.push(sid);
            }
        }
        ids.into_iter()
            .filter_map(|sid| self.by_session.get(&sid).map(|i| (sid.clone(), i)))
            .collect()
    }
}

pub(crate) fn mtime(p: &Path) -> Option<f64> {
    let m = fs::metadata(p).ok()?.modified().ok()?;
    Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    const SECRET: &str = "SECRET-PROMPT-TEXT";

    fn rec(v: Value) -> String {
        format!("{v}\n")
    }

    fn assistant(mid: &str, ts: &str, out: u64) -> String {
        rec(json!({
            "type": "assistant", "timestamp": ts,
            "message": {
                "id": mid, "model": "claude-opus-5-5",
                "content": [{"type": "text", "text": SECRET}],
                "usage": {"input_tokens": 10, "output_tokens": out,
                          "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 100}
            }
        }))
    }

    fn transcript(dir: &Path) -> PathBuf {
        let p = dir.join("-home-u-proj").join("sess-1.jsonl");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let body = [
            rec(json!({"type": "user", "timestamp": "2026-12-10T10:00:00Z", "message": {"content": SECRET}})),
            assistant("m1", "2026-12-10T10:00:05Z", 50),
            assistant("m1", "2026-12-10T10:00:06Z", 80), // streamed duplicate
            rec(json!({"type": "ai-title", "aiTitle": "Fix the widget"})),
            rec(json!({"type": "user", "timestamp": "2026-12-10T10:00:07Z",
                       "toolUseResult": {"type": "update", "structuredPatch": [{"lines": [" a", "-b", "+c", "+d"]}]}})),
            rec(json!({"type": "user", "timestamp": "2026-12-10T10:00:08Z",
                       "toolUseResult": {"type": "create", "content": "x\ny\nz"}})),
            "{\"type\":\"assistant\",\"truncated".to_string(), // partial line being written
        ]
        .concat();
        fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn reads_metadata_and_dedupes_streamed_messages() {
        let d = tempfile::tempdir().unwrap();
        let mut t = TranscriptInfo::new(transcript(d.path()));
        assert!(t.update());
        assert_eq!(t.title(), Some("Fix the widget"));
        assert_eq!(t.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(t.messages.keys().collect::<Vec<_>>(), ["m1"]);
        assert_eq!(t.tokens(), (110, 80));
        assert_eq!(t.lines(), (2 + 3, 1));
        // opus 5.5: 10*4 + 100*5 + 1000*0.2 + 80*20 per MTok
        assert!((t.cost() - (40.0 + 500.0 + 200.0 + 1600.0) / 1e6).abs() < 1e-12);
    }

    #[test]
    fn partial_line_is_completed_on_next_read() {
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut t = TranscriptInfo::new(&p);
        t.update();
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(
            f,
            "\"}}\n{}",
            rec(json!({"type": "custom-title", "customTitle": "Renamed"}))
        )
        .unwrap();
        assert!(t.update());
        assert_eq!(t.title(), Some("Renamed"));
        assert!(!t.update());
    }

    #[test]
    fn remote_control_follows_latest_bridge_record() {
        const BRIDGE: &str = "cse_SECRET_BRIDGE_ID";
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut t = TranscriptInfo::new(&p);
        t.update();
        assert!(!t.remote);
        let bridge = |id: &str| {
            let v = json!({"type": "bridge-session", "bridgeSessionId": id, "lastSequenceNum": 3,
                           "ownerAccountUuid": "SECRET-OWNER", "sessionId": "sess-1"});
            rec(v)
        };
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(f, "\"}}\n{}", bridge(BRIDGE)).unwrap();
        t.update();
        assert!(t.remote);
        let dump = format!("{t:?}");
        assert!(!dump.contains(BRIDGE) && !dump.contains("SECRET-OWNER"));
        write!(f, "{}", bridge("")).unwrap();
        t.update();
        assert!(!t.remote);
    }

    #[test]
    fn experiment_follows_latest_atis_record() {
        const ATIS: &str = "SECRET0atis0id00";
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut t = TranscriptInfo::new(&p);
        t.update();
        assert!(!t.experiment);
        let latch = |a: &str| rec(json!({"type": "atis-latch", "atis": a, "sessionId": "sess-1"}));
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(f, "\"}}\n{}", latch(ATIS)).unwrap();
        t.update();
        assert!(t.experiment);
        assert!(!format!("{t:?}").contains(ATIS));
        write!(f, "{}", latch("")).unwrap();
        t.update();
        assert!(!t.experiment);
    }

    #[test]
    fn last_model_skips_sidechain_and_synthetic() {
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut t = TranscriptInfo::new(&p);
        t.update();
        let opus = Some((
            "claude-opus-5-5".to_string(),
            parse_ts("2026-12-10T10:00:06Z").unwrap(),
        ));
        assert_eq!(t.last_model, opus);
        let reply = |model: &str, ts: &str, sidechain: bool| {
            let v = json!({"type": "assistant", "timestamp": ts, "isSidechain": sidechain,
                           "message": {"id": ts, "model": model, "content": []}});
            rec(v)
        };
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(
            f,
            "\"}}\n{}{}",
            reply("claude-haiku-5-5", "2026-12-10T10:01:00Z", true),
            reply("<synthetic>", "2026-12-10T10:02:00Z", false)
        )
        .unwrap();
        t.update();
        assert_eq!(t.last_model, opus);
        write!(
            f,
            "{}",
            reply("claude-sonnet-5-5", "2026-12-10T10:03:00Z", false)
        )
        .unwrap();
        t.update();
        assert_eq!(t.last_model.unwrap().0, "claude-sonnet-5-5");
    }

    #[test]
    fn tracks_background_tasks_until_notified() {
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut t = TranscriptInfo::new(&p);
        t.update();
        let started = |id: &str| {
            rec(json!({"type": "user", "timestamp": "2026-12-10T10:01:00Z",
                       "toolUseResult": {"stdout": "", "backgroundTaskId": id}}))
        };
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(f, "\"}}\n{}{}", started("b1"), started("b2")).unwrap();
        t.update();
        assert_eq!(t.bg_tasks.len(), 2);
        let done = "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>";
        write!(
            f,
            "{}",
            rec(json!({"type": "user", "timestamp": "2026-12-10T10:02:00Z",
                                    "message": {"content": done}}))
        )
        .unwrap();
        t.update();
        assert_eq!(t.bg_tasks.keys().collect::<Vec<_>>(), ["b2"]);
        assert_eq!(
            task_notification_id("plain text <task-id>x</task-id>"),
            None
        );
    }

    #[test]
    fn cost_state_overrides_estimate() {
        let d = tempfile::tempdir().unwrap();
        let p = transcript(d.path());
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        write!(
            f,
            "\n{}",
            rec(json!({"type": "cost-state", "totalCostUSD": 0.97, "totalLinesAdded": 2, "totalLinesRemoved": 0}))
        )
        .unwrap();
        let mut t = TranscriptInfo::new(&p);
        t.update();
        assert_eq!(t.cost(), 0.97);
        assert_eq!(t.lines(), (2, 0));
    }

    #[test]
    fn no_message_text_retained() {
        let d = tempfile::tempdir().unwrap();
        let mut t = TranscriptInfo::new(transcript(d.path()));
        t.update();
        assert!(!format!("{t:?}").contains(SECRET));
    }

    #[test]
    fn index_finds_by_session_id() {
        let d = tempfile::tempdir().unwrap();
        transcript(d.path());
        let mut idx = TranscriptIndex::new(d.path());
        assert_eq!(
            idx.get("sess-1").and_then(|i| i.title()),
            Some("Fix the widget")
        );
        assert!(idx.get("missing").is_none());
        let ids: Vec<String> = idx.all_since(0.0).into_iter().map(|(s, _)| s).collect();
        assert_eq!(ids, ["sess-1"]);
    }

    #[test]
    fn parses_timestamps() {
        assert_eq!(parse_ts("1970-01-01T00:00:10Z"), Some(10.0));
        assert_eq!(parse_ts("1970-01-01T01:00:10.5+01:00"), Some(10.5));
        assert_eq!(parse_ts("nope"), None);
    }
}
