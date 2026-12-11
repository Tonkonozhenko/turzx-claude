//! Activity model shared by the tracker and the renderer.
//!
//! Only titles, names and numeric metadata live here: never prompt or response text.

use chrono::NaiveDate;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionState {
    NeedsPermission,
    WaitingInput,
    Working,
    Idle,
}

impl SessionState {
    pub fn attention(self) -> bool {
        matches!(
            self,
            SessionState::NeedsPermission | SessionState::WaitingInput
        )
    }

    /// Display order: lower comes first.
    pub fn priority(self) -> u8 {
        match self {
            SessionState::NeedsPermission => 0,
            SessionState::WaitingInput => 1,
            SessionState::Working => 2,
            SessionState::Idle => 3,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SessionState::NeedsPermission => "needs-permission",
            SessionState::WaitingInput => "waiting-input",
            SessionState::Working => "working",
            SessionState::Idle => "idle",
        }
    }
}

/// Usage counters for one session (from the transcript).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Usage {
    pub cost_usd: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub lines_added: u64,
    pub lines_removed: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub session_id: String,
    pub pid: i64,
    pub title: String,
    pub project: String,
    pub cwd: String,
    pub state: SessionState,
    /// Epoch seconds.
    pub started_at: f64,
    /// Epoch seconds when the current state began.
    pub state_since: f64,
    pub last_activity: Option<f64>,
    pub model: Option<String>,
    /// Short hint, e.g. the tool name awaiting permission.
    pub detail: Option<String>,
    /// Claude Code Remote Control is connected.
    pub remote: bool,
    /// Claude Code enrolled the session in a server-side experiment (never the experiment id).
    pub experiment: bool,
    /// The newest reply came from a different model than the selected one; `model` is the
    /// served model.
    pub model_mismatch: bool,
    pub usage: Usage,
}

impl Session {
    pub fn attention(&self) -> bool {
        self.state.attention()
    }

    /// Wait time for attention and idle states, otherwise run time.
    pub fn elapsed(&self, now: f64) -> f64 {
        let base = if self.attention() || self.state == SessionState::Idle {
            self.state_since
        } else {
            self.started_at
        };
        (now - base).max(0.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecentSession {
    pub session_id: String,
    pub title: String,
    pub project: String,
    pub started_at: f64,
    pub ended_at: f64,
    pub cost_usd: f64,
}

impl RecentSession {
    pub fn duration(&self) -> f64 {
        (self.ended_at - self.started_at).max(0.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DailyTotals {
    pub day: NaiveDate,
    pub sessions: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
    pub lines_added: u64,
    pub lines_removed: u64,
}

impl DailyTotals {
    pub fn new(day: NaiveDate) -> DailyTotals {
        DailyTotals {
            day,
            sessions: 0,
            input_tokens: 0,
            output_tokens: 0,
            cost_usd: 0.0,
            lines_added: 0,
            lines_removed: 0,
        }
    }

    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LimitWindow {
    /// Percent, 0..100 (can exceed 100).
    pub used: f64,
    pub resets_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanLimits {
    /// Rolling 5-hour window.
    pub session: Option<LimitWindow>,
    pub week: Option<LimitWindow>,
    pub updated_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActivitySnapshot {
    pub now: f64,
    /// Sorted: attention first (see [`sort_sessions`]).
    pub live: Vec<Session>,
    pub recent: Vec<RecentSession>,
    pub totals: DailyTotals,
    pub last_ended_at: Option<f64>,
    pub limits: Option<PlanLimits>,
}

impl ActivitySnapshot {
    pub fn new(
        now: f64,
        mut live: Vec<Session>,
        recent: Vec<RecentSession>,
        totals: DailyTotals,
        last_ended_at: Option<f64>,
        limits: Option<PlanLimits>,
    ) -> ActivitySnapshot {
        sort_sessions(&mut live);
        ActivitySnapshot {
            now,
            live,
            recent,
            totals,
            last_ended_at,
            limits,
        }
    }

    pub fn attention(&self) -> Vec<&Session> {
        self.live.iter().filter(|s| s.attention()).collect()
    }

    pub fn count(&self, state: SessionState) -> usize {
        self.live.iter().filter(|s| s.state == state).count()
    }
}

/// Attention first (permission before your-turn), then working, then idle.
///
/// Within a group the longest-waiting attention session comes first; other groups show the most
/// recently started first.
pub fn sort_sessions(sessions: &mut [Session]) {
    sessions.sort_by(|a, b| {
        let key = |s: &Session| {
            (
                s.state.priority(),
                if s.attention() {
                    s.state_since
                } else {
                    -s.started_at
                },
            )
        };
        let (ka, kb) = (key(a), key(b));
        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn mk(sid: &str, state: SessionState, started: f64, since: f64) -> Session {
        Session {
            session_id: sid.into(),
            pid: 1,
            title: sid.into(),
            project: "p".into(),
            cwd: "/p".into(),
            state,
            started_at: started,
            state_since: since,
            last_activity: None,
            model: None,
            detail: None,
            remote: false,
            experiment: false,
            model_mismatch: false,
            usage: Usage::default(),
        }
    }

    #[test]
    fn snapshot_orders_attention_first() {
        use SessionState::*;
        let snap = ActivitySnapshot::new(
            1000.0,
            vec![
                mk("work-old", Working, 100.0, 100.0),
                mk("idle", Idle, 50.0, 50.0),
                mk("turn", WaitingInput, 10.0, 900.0),
                mk("work-new", Working, 500.0, 500.0),
                mk("perm-late", NeedsPermission, 10.0, 950.0),
                mk("perm-early", NeedsPermission, 10.0, 940.0),
            ],
            vec![],
            DailyTotals::new(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()),
            None,
            None,
        );
        let ids: Vec<&str> = snap.live.iter().map(|s| s.session_id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "perm-early",
                "perm-late",
                "turn",
                "work-new",
                "work-old",
                "idle"
            ]
        );
        let att: Vec<&str> = snap
            .attention()
            .iter()
            .map(|s| s.session_id.as_str())
            .collect();
        assert_eq!(att, ["perm-early", "perm-late", "turn"]);
        assert_eq!(snap.count(Working), 2);
    }

    #[test]
    fn elapsed_is_wait_time_for_attention_and_runtime_otherwise() {
        assert_eq!(
            mk("a", SessionState::WaitingInput, 0.0, 900.0).elapsed(1000.0),
            100.0
        );
        assert_eq!(
            mk("b", SessionState::Working, 0.0, 900.0).elapsed(1000.0),
            1000.0
        );
    }

    #[test]
    fn state_serialises_kebab_case() {
        assert_eq!(
            serde_json::to_string(&SessionState::NeedsPermission).unwrap(),
            "\"needs-permission\""
        );
    }
}
