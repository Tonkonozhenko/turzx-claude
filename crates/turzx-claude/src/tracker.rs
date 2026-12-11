//! Builds [`ActivitySnapshot`]s from the registry, hook events and transcripts.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, TimeZone};

use crate::claude::events::HookEvent;
use crate::claude::limits::LimitsReader;
use crate::claude::project_name;
use crate::claude::registry::RegistryEntry;
use crate::claude::selected::{SelectedModels, mismatch};
use crate::claude::transcript::{TranscriptIndex, TranscriptInfo};
use crate::model::{ActivitySnapshot, DailyTotals, RecentSession, Session, SessionState, Usage};

const PERMISSION_NOTIFICATIONS: &[&str] = &["permission_prompt"];
const INPUT_NOTIFICATIONS: &[&str] = &[
    "idle_prompt",
    "elicitation_dialog",
    "elicitation_url_dialog",
    "agent_needs_input",
];
/// Tools that ask the user something: their permission prompt means "your turn", not PERMISSION.
const QUESTION_TOOLS: &[&str] = &["AskUserQuestion"];
/// Background tasks older than this are assumed finished (the notification may never come).
const BG_TASK_MAX_AGE: f64 = 12.0 * 3600.0;
/// Selected-model files older than this belong to sessions that ended long ago.
const MODELS_MAX_AGE: f64 = 7.0 * 24.0 * 3600.0;
/// Detail shown for a session that asks the user a question.
pub const QUESTION: &str = "question";
const RESUME_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
];

/// State implied by one hook event, or `None` if the event says nothing about state.
pub fn state_from_event(ev: &HookEvent) -> Option<SessionState> {
    let nt = ev.notification_type.as_deref().unwrap_or("");
    match ev.event.as_str() {
        "PermissionRequest" => Some(SessionState::NeedsPermission),
        "Notification" if PERMISSION_NOTIFICATIONS.contains(&nt) => {
            Some(SessionState::NeedsPermission)
        }
        "Notification" if INPUT_NOTIFICATIONS.contains(&nt) => Some(SessionState::WaitingInput),
        "Stop" => Some(SessionState::WaitingInput),
        e if RESUME_EVENTS.contains(&e) => Some(SessionState::Working),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HookState {
    pub state: SessionState,
    pub ts: f64,
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
struct Track {
    state: SessionState,
    since: f64,
    seen_busy: bool,
    entry: Option<RegistryEntry>,
}

/// Merge the registry status and the latest hook signal into `(state, signal_ts, detail)`.
pub fn derive_state(
    entry: &RegistryEntry,
    hook: Option<&HookState>,
    seen_busy: bool,
) -> (SessionState, f64, Option<String>) {
    let reg_ts = entry.status_updated_at;
    let busy = entry.status.as_deref() == Some("busy");
    if let Some(h) = hook
        && h.ts >= reg_ts
    {
        return (h.state, h.ts, h.detail.clone());
    }
    // the registry is newer than the last hook signal (or there is none)
    if busy {
        return (SessionState::Working, reg_ts, None);
    }
    if let Some(h) = hook
        && h.state.attention()
    {
        // both agree the session waits; keep the more specific hook state
        return (h.state, h.ts, h.detail.clone());
    }
    if hook.is_some() || seen_busy {
        // a turn ended after work we observed: it's the user's turn
        return (SessionState::WaitingInput, reg_ts, None);
    }
    (SessionState::Idle, reg_ts, None)
}

/// Local calendar date of an epoch timestamp.
pub fn local_date(now: f64) -> NaiveDate {
    Local
        .timestamp_opt(now.floor() as i64, 0)
        .single()
        .map_or_else(|| Local::now().date_naive(), |d| d.date_naive())
}

/// Epoch seconds of the local midnight starting `day`.
pub fn day_start(day: NaiveDate) -> f64 {
    let midnight = day.and_hms_opt(0, 0, 0).expect("valid midnight");
    Local
        .from_local_datetime(&midnight)
        .earliest()
        .map_or(0.0, |d| d.timestamp() as f64)
}

pub fn local_midnight(now: f64) -> f64 {
    day_start(local_date(now))
}

pub type RegistryFn = Box<dyn FnMut(&Path) -> Vec<RegistryEntry>>;

pub struct Tracker {
    pub sessions_dir: PathBuf,
    pub idle_threshold: f64,
    pub recent_max: usize,
    pub recent_window: f64,
    pub totals_interval: f64,
    read_registry: RegistryFn,
    limits: Option<LimitsReader>,
    models: Option<SelectedModels>,
    hooks: HashMap<String, HookState>,
    tracks: HashMap<String, Track>,
    ended: HashMap<String, RecentSession>,
    end_hint: HashMap<String, f64>,
    index: TranscriptIndex,
    totals: Option<(DailyTotals, f64)>,
    history_loaded: bool,
}

impl Tracker {
    pub fn new(
        sessions_dir: impl Into<PathBuf>,
        projects_dir: impl Into<PathBuf>,
        read_registry: RegistryFn,
    ) -> Tracker {
        Tracker {
            sessions_dir: sessions_dir.into(),
            idle_threshold: 30.0 * 60.0,
            recent_max: 5,
            recent_window: 24.0 * 3600.0,
            totals_interval: 5.0,
            read_registry,
            limits: None,
            models: None,
            hooks: HashMap::new(),
            tracks: HashMap::new(),
            ended: HashMap::new(),
            end_hint: HashMap::new(),
            index: TranscriptIndex::new(projects_dir),
            totals: None,
            history_loaded: false,
        }
    }

    pub fn with_limits(mut self, file: impl Into<PathBuf>) -> Tracker {
        self.limits = Some(LimitsReader::new(file));
        self
    }

    /// Read selected models from `dir` (written by `turzx-claude statusline`) to detect model
    /// mismatches. Files of sessions that end are deleted.
    pub fn with_models(mut self, dir: impl Into<PathBuf>) -> Tracker {
        self.models = Some(SelectedModels::new(dir));
        self
    }

    /// Delete selected-model files untouched for a week: their sessions ended while the daemon
    /// was not running.
    pub fn sweep_models(&mut self, now: f64) {
        if let Some(m) = self.models.as_mut() {
            m.sweep(now, MODELS_MAX_AGE);
        }
    }

    pub fn apply_events(&mut self, events: &[HookEvent]) {
        for ev in events {
            if ev.event == "SessionEnd" {
                self.end_hint.insert(ev.session_id.clone(), ev.ts);
                self.hooks.remove(&ev.session_id);
                continue;
            }
            let Some(state) = state_from_event(ev) else {
                continue;
            };
            let prev = self.hooks.get(&ev.session_id);
            if prev.is_some_and(|p| p.ts > ev.ts) {
                continue; // out of order
            }
            let asking = ev.event == "PermissionRequest"
                && ev
                    .tool
                    .as_deref()
                    .is_some_and(|t| QUESTION_TOOLS.contains(&t));
            // the permission_prompt notification that follows a question keeps it a question
            let still_asking = state == SessionState::NeedsPermission
                && ev.event == "Notification"
                && prev.is_some_and(|p| {
                    p.state == SessionState::WaitingInput && p.detail.as_deref() == Some(QUESTION)
                });
            if still_asking {
                continue; // same question, keep its start time
            }
            if asking {
                self.hooks.insert(
                    ev.session_id.clone(),
                    HookState {
                        state: SessionState::WaitingInput,
                        ts: ev.ts,
                        detail: Some(QUESTION.into()),
                    },
                );
                continue;
            }
            let mut detail = if state == SessionState::NeedsPermission {
                ev.tool.clone()
            } else {
                None
            };
            if let Some(p) = prev
                && state == p.state
                && state == SessionState::NeedsPermission
                && detail.is_none()
            {
                detail = p.detail.clone(); // Notification after PermissionRequest: keep the tool name
            }
            self.hooks.insert(
                ev.session_id.clone(),
                HookState {
                    state,
                    ts: ev.ts,
                    detail,
                },
            );
        }
    }

    pub fn snapshot(&mut self, now: f64) -> ActivitySnapshot {
        let registry = (self.read_registry)(&self.sessions_dir);
        let mut entries: Vec<RegistryEntry> = Vec::with_capacity(registry.len());
        for e in registry {
            // last entry per session id wins, like a dict
            entries.retain(|x| x.session_id != e.session_id);
            entries.push(e);
        }
        let ids: HashSet<String> = entries.iter().map(|e| e.session_id.clone()).collect();
        let mut live = Vec::with_capacity(entries.len());

        for entry in &entries {
            let sid = &entry.session_id;
            let prev_busy = self.tracks.get(sid).is_some_and(|t| t.seen_busy);
            let seen_busy = prev_busy || entry.status.as_deref() == Some("busy");
            let (mut state, sig_ts, mut detail) =
                derive_state(entry, self.hooks.get(sid), seen_busy);
            // a background task still running: Claude continues on its own when it ends
            let bg = self.running_bg_tasks(sid, now);
            if bg > 0 && state == SessionState::WaitingInput && detail.as_deref() != Some(QUESTION)
            {
                state = SessionState::Working;
                detail = Some(format!("{bg} bg task{}", if bg == 1 { "" } else { "s" }));
            }
            let track = self.tracks.entry(sid.clone()).or_insert(Track {
                state,
                since: sig_ts,
                seen_busy,
                entry: None,
            });
            if track.state != state {
                track.state = state;
                track.since = sig_ts.max(track.since);
            }
            track.seen_busy = seen_busy;
            track.entry = Some(entry.clone());
            let since = track.since;
            if state == SessionState::WaitingInput && now - since > self.idle_threshold {
                state = SessionState::Idle;
            }
            live.push(self.session(entry, state, since, detail));
        }

        // sessions that disappeared from the registry -> recent history
        let gone: Vec<String> = self
            .tracks
            .keys()
            .filter(|s| !ids.contains(*s))
            .cloned()
            .collect();
        for sid in gone {
            let track = self.tracks.remove(&sid).expect("listed above");
            self.hooks.remove(&sid);
            if let Some(m) = self.models.as_mut() {
                m.remove(&sid);
            }
            if let Some(e) = track.entry {
                let ended = self.end_hint.remove(&sid).unwrap_or(now);
                let r = self.recent_from(&sid, Some(e.started_at), ended, Some(&e.cwd));
                self.ended.insert(sid, r);
            }
        }

        if !self.history_loaded {
            self.load_history(now, &ids);
            self.history_loaded = true;
        }

        let mut recent: Vec<RecentSession> = self
            .ended
            .values()
            .filter(|r| now - r.ended_at <= self.recent_window)
            .cloned()
            .collect();
        recent.sort_by(|a, b| b.ended_at.total_cmp(&a.ended_at));
        recent.truncate(self.recent_max);
        let last_ended_at = recent.first().map(|r| r.ended_at);
        let totals = self.daily_totals(now, &ids);
        let limits = self.limits.as_mut().and_then(|l| l.read(now));
        ActivitySnapshot::new(now, live, recent, totals, last_ended_at, limits)
    }

    fn running_bg_tasks(&mut self, sid: &str, now: f64) -> usize {
        self.index.get(sid).map_or(0, |t| {
            t.bg_tasks
                .values()
                .filter(|started| now - **started < BG_TASK_MAX_AGE)
                .count()
        })
    }

    fn session(
        &mut self,
        e: &RegistryEntry,
        state: SessionState,
        since: f64,
        detail: Option<String>,
    ) -> Session {
        let selected = self.models.as_mut().and_then(|m| m.get(&e.session_id));
        let t = self.index.get(&e.session_id);
        let project = project_name(&e.cwd);
        let model_mismatch = mismatch(t.and_then(|t| t.last_model.as_ref()), selected.as_ref());
        Session {
            session_id: e.session_id.clone(),
            pid: e.pid,
            title: title(e, t, &project),
            cwd: e.cwd.clone(),
            state,
            started_at: e.started_at,
            state_since: since,
            last_activity: t.and_then(|t| t.last_assistant_ts),
            model: t.and_then(|t| t.model.clone()),
            detail,
            remote: t.is_some_and(|t| t.remote),
            experiment: t.is_some_and(|t| t.experiment),
            model_mismatch,
            usage: t.map(usage).unwrap_or_default(),
            project,
        }
    }

    fn recent_from(
        &mut self,
        sid: &str,
        started: Option<f64>,
        ended: f64,
        cwd: Option<&str>,
    ) -> RecentSession {
        let t = self.index.get(sid);
        let cwd = cwd
            .map(str::to_string)
            .or_else(|| t.and_then(|t| t.cwd.clone()))
            .unwrap_or_default();
        let mut project = project_name(&cwd);
        if project.is_empty() {
            project = "?".into();
        }
        let title = t
            .and_then(|t| t.title())
            .map_or_else(|| project.clone(), str::to_string);
        let start = started
            .or_else(|| t.and_then(|t| t.first_ts))
            .unwrap_or(ended);
        RecentSession {
            session_id: sid.to_string(),
            title,
            project,
            started_at: start,
            ended_at: ended,
            cost_usd: t.map_or(0.0, TranscriptInfo::cost),
        }
    }

    /// Seed recent history from transcripts of sessions that ended before we started.
    fn load_history(&mut self, now: f64, live: &HashSet<String>) {
        let candidates: Vec<(String, f64, f64, Option<String>)> = self
            .index
            .all_since(now - self.recent_window)
            .into_iter()
            .filter(|(sid, t)| !live.contains(sid) && t.last_ts.is_some() && t.first_ts.is_some())
            .filter(|(_, t)| t.cost_state.is_some() || !t.messages.is_empty())
            .map(|(sid, t)| {
                let (mut start, mut end) = (t.first_ts.unwrap(), t.last_ts.unwrap());
                if let Some(cs) = &t.cost_state
                    && let Some(st) = cs.start_time
                {
                    start = st;
                    if let Some(d) = cs.duration {
                        end = end.max(st + d);
                    }
                }
                (sid, start, end, t.cwd.clone())
            })
            .collect();
        for (sid, start, end, cwd) in candidates {
            if self.ended.contains_key(&sid) {
                continue;
            }
            let r = self.recent_from(&sid, Some(start), end, cwd.as_deref());
            self.ended.insert(sid, r);
        }
    }

    fn daily_totals(&mut self, now: f64, live: &HashSet<String>) -> DailyTotals {
        let today = local_date(now);
        if let Some((t, at)) = &self.totals
            && t.day == today
            && now - at < self.totals_interval
        {
            return t.clone();
        }
        let midnight = day_start(today);
        let tomorrow = day_start(today.succ_opt().expect("date in range"));
        let mut totals = DailyTotals::new(today);
        for (sid, t) in self.index.all_since(midnight) {
            let mut counted = live.contains(&sid);
            for m in t
                .messages
                .values()
                .filter(|m| midnight <= m.ts && m.ts < tomorrow)
            {
                counted = true;
                totals.input_tokens += m.input_tokens;
                totals.output_tokens += m.output_tokens;
                totals.cost_usd += m.cost_usd;
            }
            for c in t
                .line_changes
                .iter()
                .filter(|c| midnight <= c.ts && c.ts < tomorrow)
            {
                counted = true;
                totals.lines_added += c.added;
                totals.lines_removed += c.removed;
            }
            totals.sessions += u64::from(counted);
        }
        self.totals = Some((totals.clone(), now));
        totals
    }
}

fn title(e: &RegistryEntry, t: Option<&TranscriptInfo>, project: &str) -> String {
    if let Some(ct) = t.and_then(|t| t.custom_title.as_deref()) {
        return ct.to_string();
    }
    if let Some(name) = &e.name
        && e.name_source.as_deref().is_some_and(|s| s != "derived")
    {
        return name.clone();
    }
    if let Some(ai) = t.and_then(|t| t.ai_title.as_deref()) {
        return ai.to_string();
    }
    project.to_string()
}

fn usage(t: &TranscriptInfo) -> Usage {
    let (input_tokens, output_tokens) = t.tokens();
    let (lines_added, lines_removed) = t.lines();
    Usage {
        cost_usd: t.cost(),
        input_tokens,
        output_tokens,
        lines_added,
        lines_removed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::SessionState as S;
    use serde_json::json;
    use std::cell::RefCell;
    use std::fs;
    use std::rc::Rc;

    fn t0() -> f64 {
        let dt = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap();
        Local.from_local_datetime(&dt).unwrap().timestamp() as f64
    }

    fn entry(sid: &str, status: &str, status_ts: f64) -> RegistryEntry {
        RegistryEntry {
            pid: 1,
            session_id: sid.into(),
            cwd: "/home/u/projects/turzx".into(),
            name: None,
            name_source: None,
            status: Some(status.into()),
            started_at: t0() - 600.0,
            updated_at: status_ts,
            status_updated_at: status_ts,
            proc_start: None,
            kind: Some("interactive".into()),
        }
    }

    fn ev(event: &str, ts: f64, nt: Option<&str>, sid: &str, tool: Option<&str>) -> HookEvent {
        HookEvent {
            ts,
            session_id: sid.into(),
            event: event.into(),
            notification_type: nt.map(Into::into),
            tool: tool.map(Into::into),
        }
    }

    fn hs(state: S, ts: f64) -> HookState {
        HookState {
            state,
            ts,
            detail: None,
        }
    }

    #[test]
    fn derive_state_table() {
        let t = t0();
        let rows: &[(&str, Option<HookState>, bool, S)] = &[
            // busy session: registry busy, no newer attention event -> working
            ("busy", None, true, S::Working),
            (
                "busy",
                Some(hs(S::NeedsPermission, t - 5.0)),
                true,
                S::Working,
            ),
            // permission prompt newer than registry -> needs-permission
            (
                "busy",
                Some(hs(S::NeedsPermission, t + 1.0)),
                true,
                S::NeedsPermission,
            ),
            // registry later flips to idle while waiting: keep the specific hook state
            (
                "idle",
                Some(hs(S::NeedsPermission, t - 1.0)),
                true,
                S::NeedsPermission,
            ),
            // turn finished (Stop) -> waiting-input
            (
                "idle",
                Some(hs(S::WaitingInput, t + 1.0)),
                true,
                S::WaitingInput,
            ),
            // user replies -> working
            ("busy", Some(hs(S::Working, t + 1.0)), true, S::Working),
            // no hooks installed: busy -> idle still means it's the user's turn
            ("idle", None, true, S::WaitingInput),
            // fresh session never seen busy -> idle
            ("idle", None, false, S::Idle),
        ];
        for (status, hook, seen_busy, expected) in rows {
            let (state, _, _) = derive_state(&entry("s1", status, t), hook.as_ref(), *seen_busy);
            assert_eq!(state, *expected, "{status} {hook:?} {seen_busy}");
        }
    }

    #[test]
    fn state_from_event_table() {
        let rows: &[(&str, Option<&str>, Option<S>)] = &[
            ("PermissionRequest", None, Some(S::NeedsPermission)),
            (
                "Notification",
                Some("permission_prompt"),
                Some(S::NeedsPermission),
            ),
            ("Notification", Some("idle_prompt"), Some(S::WaitingInput)),
            (
                "Notification",
                Some("elicitation_dialog"),
                Some(S::WaitingInput),
            ),
            ("Notification", Some("auth_success"), None),
            ("Stop", None, Some(S::WaitingInput)),
            ("UserPromptSubmit", None, Some(S::Working)),
            ("PreToolUse", None, Some(S::Working)),
            ("SessionStart", None, None),
        ];
        for (event, nt, expected) in rows {
            assert_eq!(
                state_from_event(&ev(event, t0(), *nt, "s1", None)),
                *expected,
                "{event} {nt:?}"
            );
        }
    }

    struct Setup {
        tracker: Tracker,
        registry: Rc<RefCell<Vec<RegistryEntry>>>,
        projects: PathBuf,
        _dir: tempfile::TempDir,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let projects = dir.path().join("projects");
        fs::create_dir_all(projects.join("-home-u-projects-turzx")).unwrap();
        let registry: Rc<RefCell<Vec<RegistryEntry>>> = Rc::default();
        let r = registry.clone();
        let tracker = Tracker::new(
            dir.path().join("sessions"),
            &projects,
            Box::new(move |_| r.borrow().clone()),
        );
        Setup {
            tracker,
            registry,
            projects,
            _dir: dir,
        }
    }

    #[test]
    fn permission_then_approve_then_stop() {
        let t = t0();
        let mut s = setup();
        s.registry.borrow_mut().push(entry("s1", "busy", t - 10.0));
        assert_eq!(s.tracker.snapshot(t).live[0].state, S::Working);

        s.tracker
            .apply_events(&[ev("PermissionRequest", t + 0.5, None, "s1", Some("Bash"))]);
        let snap = s.tracker.snapshot(t + 1.0);
        let sess = &snap.live[0];
        assert_eq!(
            (sess.state, sess.detail.as_deref()),
            (S::NeedsPermission, Some("Bash"))
        );
        assert!((sess.elapsed(t + 1.0) - 0.5).abs() < 1e-9);

        s.tracker
            .apply_events(&[ev("PreToolUse", t + 4.0, None, "s1", None)]);
        let snap = s.tracker.snapshot(t + 5.0);
        assert_eq!(snap.live[0].state, S::Working);
        assert!(snap.attention().is_empty());

        s.tracker
            .apply_events(&[ev("Stop", t + 8.0, None, "s1", None)]);
        s.registry.borrow_mut()[0] = entry("s1", "idle", t + 8.1);
        let snap = s.tracker.snapshot(t + 9.0);
        assert_eq!(snap.live[0].state, S::WaitingInput);
        assert_eq!(snap.attention().len(), 1);

        s.tracker
            .apply_events(&[ev("UserPromptSubmit", t + 19.0, None, "s1", None)]);
        assert_eq!(s.tracker.snapshot(t + 20.0).live[0].state, S::Working);
    }

    #[test]
    fn ask_user_question_is_your_turn() {
        let t = t0();
        let mut s = setup();
        s.registry.borrow_mut().push(entry("s1", "busy", t - 10.0));
        s.tracker.apply_events(&[
            ev("PreToolUse", t, None, "s1", Some("AskUserQuestion")),
            ev(
                "PermissionRequest",
                t + 0.1,
                None,
                "s1",
                Some("AskUserQuestion"),
            ),
            ev(
                "Notification",
                t + 6.0,
                Some("permission_prompt"),
                "s1",
                None,
            ),
        ]);
        s.registry.borrow_mut()[0] = entry("s1", "waiting", t + 0.2);
        let snap = s.tracker.snapshot(t + 7.0);
        let sess = &snap.live[0];
        assert_eq!(
            (sess.state, sess.detail.as_deref()),
            (S::WaitingInput, Some(QUESTION))
        );
        assert!((sess.elapsed(t + 7.0) - 6.9).abs() < 1e-6); // waiting since the question

        // a real permission prompt afterwards is PERMISSION again
        s.tracker.apply_events(&[
            ev("PreToolUse", t + 10.0, None, "s1", Some("Bash")),
            ev("PermissionRequest", t + 10.1, None, "s1", Some("Bash")),
            ev(
                "Notification",
                t + 16.0,
                Some("permission_prompt"),
                "s1",
                None,
            ),
        ]);
        let snap = s.tracker.snapshot(t + 17.0);
        assert_eq!(
            (snap.live[0].state, snap.live[0].detail.as_deref()),
            (S::NeedsPermission, Some("Bash"))
        );
    }

    #[test]
    fn remote_control_flag_reaches_live_session() {
        let t = t0();
        let mut s = setup();
        let bridge =
            json!({"type": "bridge-session", "bridgeSessionId": "cse_1", "sessionId": "s1"});
        fs::write(
            s.projects.join("-home-u-projects-turzx/s1.jsonl"),
            format!("{bridge}\n"),
        )
        .unwrap();
        s.registry.borrow_mut().extend([
            entry("s1", "busy", t),
            entry("s2", "busy", t), // no transcript
        ]);
        let snap = s.tracker.snapshot(t + 1.0);
        let remote = |sid: &str| {
            snap.live
                .iter()
                .find(|x| x.session_id == sid)
                .unwrap()
                .remote
        };
        assert!(remote("s1"));
        assert!(!remote("s2"));
    }

    #[test]
    fn experiment_and_model_mismatch_reach_live_session() {
        let t = t0();
        let mut s = setup();
        let models = s._dir.path().join("models");
        fs::create_dir_all(&models).unwrap();
        s.tracker = s.tracker.with_models(&models);
        let iso = |at: f64| {
            chrono::DateTime::from_timestamp(at as i64, 0)
                .unwrap()
                .to_rfc3339()
        };
        let reply = |sid: &str, model: &str| {
            let latch = json!({"type": "atis-latch", "atis": "SECRET0atis0id00", "sessionId": sid});
            let msg = json!({"type": "assistant", "timestamp": iso(t),
                             "message": {"id": sid, "model": model, "content": []}});
            fs::write(
                s.projects
                    .join(format!("-home-u-projects-turzx/{sid}.jsonl")),
                format!("{latch}\n{msg}\n"),
            )
            .unwrap();
        };
        reply("s1", "claude-sonnet-5-5");
        reply("s2", "claude-opus-5-5");
        let selected = format!(r#"{{"model":"claude-opus-5-5[1m]","since":{}}}"#, t - 60.0);
        fs::write(models.join("s1.json"), &selected).unwrap();
        fs::write(models.join("s2.json"), &selected).unwrap();
        s.registry.borrow_mut().extend([
            entry("s1", "busy", t),
            entry("s2", "busy", t),
            entry("s3", "busy", t), // no transcript, no model file
        ]);
        let snap = s.tracker.snapshot(t + 1.0);
        let flags = |sid: &str| {
            let x = snap.live.iter().find(|x| x.session_id == sid).unwrap();
            (x.experiment, x.model_mismatch)
        };
        assert_eq!(flags("s1"), (true, true));
        assert_eq!(flags("s2"), (true, false));
        assert_eq!(flags("s3"), (false, false));
        let dump = serde_json::to_string(&snap).unwrap();
        assert!(!dump.contains("SECRET0atis0id00"));

        // s1 ends: its model file goes; an old orphan is swept
        s.registry.borrow_mut().retain(|e| e.session_id != "s1");
        s.tracker.snapshot(t + 2.0);
        assert!(!models.join("s1.json").exists() && models.join("s2.json").exists());
        s.tracker
            .sweep_models(crate::input::wall_clock() + 8.0 * 24.0 * 3600.0);
        assert!(!models.join("s2.json").exists());
    }

    #[test]
    fn running_background_task_keeps_session_working() {
        use std::io::Write;
        let t = t0();
        let mut s = setup();
        let path = s.projects.join("-home-u-projects-turzx/s1.jsonl");
        let ts = chrono::DateTime::from_timestamp(t as i64, 0)
            .unwrap()
            .to_rfc3339();
        let started = json!({"type": "user", "timestamp": ts, "toolUseResult": {"stdout": "", "backgroundTaskId": "b1"}});
        fs::write(&path, format!("{started}\n")).unwrap();
        s.registry.borrow_mut().push(entry("s1", "idle", t + 2.0));
        s.tracker
            .apply_events(&[ev("Stop", t + 2.0, None, "s1", None)]);
        let snap = s.tracker.snapshot(t + 3.0);
        assert_eq!(
            (snap.live[0].state, snap.live[0].detail.as_deref()),
            (S::Working, Some("1 bg task"))
        );
        assert!(snap.attention().is_empty());

        let done = json!({"type": "user", "timestamp": ts,
                          "message": {"content": "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n</task-notification>"}});
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(format!("{done}\n").as_bytes())
            .unwrap();
        let snap = s.tracker.snapshot(t + 4.0);
        assert_eq!(
            (snap.live[0].state, snap.live[0].detail.as_deref()),
            (S::WaitingInput, None)
        );
        // a task whose notification never came stops counting after BG_TASK_MAX_AGE
        let mut s2 = setup();
        fs::write(
            s2.projects.join("-home-u-projects-turzx/s1.jsonl"),
            format!("{started}\n"),
        )
        .unwrap();
        s2.registry.borrow_mut().push(entry("s1", "idle", t + 2.0));
        s2.tracker
            .apply_events(&[ev("Stop", t + 2.0, None, "s1", None)]);
        assert_eq!(
            s2.tracker.snapshot(t + BG_TASK_MAX_AGE + 1.0).live[0].detail,
            None
        );
    }

    #[test]
    fn long_wait_becomes_idle() {
        let t = t0();
        let mut s = setup();
        s.registry.borrow_mut().push(entry("s1", "idle", t));
        s.tracker.apply_events(&[ev("Stop", t, None, "s1", None)]);
        assert_eq!(s.tracker.snapshot(t).live[0].state, S::WaitingInput);
        let snap = s.tracker.snapshot(t + 31.0 * 60.0);
        assert_eq!(snap.live[0].state, S::Idle);
        assert!(snap.attention().is_empty());
    }

    #[test]
    fn two_blocked_sessions_ordered() {
        let t = t0();
        let mut s = setup();
        s.registry
            .borrow_mut()
            .extend([entry("a", "idle", t - 1.0), entry("b", "busy", t - 1.0)]);
        s.tracker.apply_events(&[
            ev("Stop", t, None, "a", None),
            ev("Notification", t, Some("permission_prompt"), "b", None),
        ]);
        let snap = s.tracker.snapshot(t);
        let got: Vec<(&str, S)> = snap
            .live
            .iter()
            .map(|x| (x.session_id.as_str(), x.state))
            .collect();
        assert_eq!(got, [("b", S::NeedsPermission), ("a", S::WaitingInput)]);
        assert_eq!(snap.attention().len(), 2);
    }

    #[test]
    fn ended_session_moves_to_recent_with_title_and_cost() {
        let t = t0();
        let mut s = setup();
        fs::write(
            s.projects.join("-home-u-projects-turzx/s1.jsonl"),
            format!(
                "{}\n{}\n",
                json!({"type": "ai-title", "aiTitle": "Checkout API refactor"}),
                json!({"type": "cost-state", "totalCostUSD": 0.97, "totalLinesAdded": 2, "totalLinesRemoved": 0})
            ),
        )
        .unwrap();
        s.registry.borrow_mut().push(entry("s1", "busy", t));
        let snap = s.tracker.snapshot(t);
        assert_eq!(snap.live[0].title, "Checkout API refactor");
        assert_eq!(snap.live[0].project, "turzx");

        s.registry.borrow_mut().clear();
        let snap = s.tracker.snapshot(t + 60.0);
        assert!(snap.live.is_empty());
        let r = &snap.recent[0];
        assert_eq!(
            (r.title.as_str(), r.cost_usd, r.ended_at),
            ("Checkout API refactor", 0.97, t + 60.0)
        );
        assert!((r.duration() - 660.0).abs() < 1e-6);
    }

    #[test]
    fn title_preference() {
        let t = t0();
        let mut s = setup();
        let mut e = entry("s1", "busy", t);
        e.name = Some("turzx-88".into());
        e.name_source = Some("derived".into());
        s.registry.borrow_mut().push(e.clone());
        assert_eq!(s.tracker.snapshot(t).live[0].title, "turzx"); // placeholder name -> project
        e.name = Some("My custom name".into());
        e.name_source = Some("user".into());
        s.registry.borrow_mut()[0] = e;
        assert_eq!(s.tracker.snapshot(t).live[0].title, "My custom name");
    }

    fn assistant(mid: &str, ts: &str, out: u64, cwd: &str) -> String {
        format!(
            "{}\n",
            json!({"type": "assistant", "timestamp": ts, "cwd": cwd,
                   "message": {"id": mid, "model": "claude-opus-5-5",
                               "usage": {"input_tokens": 100, "output_tokens": out}}})
        )
    }

    fn local_iso(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> (String, f64) {
        let dt = Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(y, mo, d)
                    .unwrap()
                    .and_hms_opt(h, mi, 0)
                    .unwrap(),
            )
            .unwrap();
        (dt.to_rfc3339(), dt.timestamp() as f64)
    }

    #[test]
    fn daily_totals_and_midnight_rollover() {
        let mut s = setup();
        let (day1, day1_ts) = local_iso(2026, 12, 10, 23, 50);
        let (day2, day2_ts) = local_iso(2026, 12, 11, 0, 5);
        let p = s.projects.join("-home-u-projects-turzx/s9.jsonl");
        let cwd = "/home/u/projects/turzx";
        fs::write(
            &p,
            [
                assistant("m1", &day1, 1000, cwd),
                assistant("m2", &day2, 10, cwd),
                format!(
                    "{}\n",
                    json!({"type": "user", "timestamp": day1,
                           "toolUseResult": {"type": "update", "structuredPatch": [{"lines": ["+a", "+b", "-c"]}]}})
                ),
            ]
            .concat(),
        )
        .unwrap();
        let t = s.tracker.snapshot(day1_ts + 60.0).totals;
        assert_eq!(
            (
                t.day.to_string().as_str(),
                t.sessions,
                t.input_tokens,
                t.output_tokens
            ),
            ("2026-12-10", 1, 100, 1000)
        );
        assert_eq!((t.lines_added, t.lines_removed), (2, 1));
        assert!((t.cost_usd - (100.0 * 4.0 + 1000.0 * 20.0) / 1e6).abs() < 1e-12);

        // the file was appended to after midnight
        let ft = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(day2_ts);
        fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(ft)
            .unwrap();
        let t = s.tracker.snapshot(day2_ts + 60.0).totals;
        assert_eq!(
            (
                t.day.to_string().as_str(),
                t.sessions,
                t.output_tokens,
                t.lines_added
            ),
            ("2026-12-11", 1, 10, 0)
        );
    }

    #[test]
    fn history_seeded_from_transcripts_on_start() {
        let t = t0();
        let mut s = setup();
        let ts = Local
            .timestamp_opt((t - 3600.0) as i64, 0)
            .unwrap()
            .to_rfc3339();
        fs::write(
            s.projects.join("-home-u-projects-turzx/old.jsonl"),
            assistant("m1", &ts, 5, "/home/u/projects/ops"),
        )
        .unwrap();
        let snap = s.tracker.snapshot(t);
        let got: Vec<(&str, &str)> = snap
            .recent
            .iter()
            .map(|r| (r.session_id.as_str(), r.project.as_str()))
            .collect();
        assert_eq!(got, [("old", "ops")]);
    }

    #[test]
    fn history_uses_cost_state_times() {
        let t = t0();
        let mut s = setup();
        let ts = Local
            .timestamp_opt((t - 3600.0) as i64, 0)
            .unwrap()
            .to_rfc3339();
        let start_ms = ((t - 3700.0) * 1000.0) as i64;
        fs::write(
            s.projects.join("-home-u-projects-turzx/old.jsonl"),
            assistant("m1", &ts, 5, "/home/u/projects/turzx")
                + &format!("{}\n", json!({"type": "cost-state", "totalCostUSD": 0.2, "startTime": start_ms, "totalDuration": 136_000})),
        )
        .unwrap();
        let r = &s.tracker.snapshot(t).recent[0];
        assert!((r.started_at - (t - 3700.0)).abs() < 1e-6);
        assert!((r.duration() - 136.0).abs() <= 1.0);
    }
}
