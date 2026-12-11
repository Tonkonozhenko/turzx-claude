//! Demo scenarios mirroring the Figma frames, for review and golden tests.

use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, TimeZone};

use super::renderer::{RenderOptions, Renderer};
use crate::model::{
    ActivitySnapshot, DailyTotals, LimitWindow, PlanLimits, RecentSession, Session,
    SessionState as S, Usage,
};

/// 2026-12-10 17:42 local time.
pub fn now() -> f64 {
    let dt = NaiveDate::from_ymd_opt(2026, 12, 10)
        .unwrap()
        .and_hms_opt(17, 42, 0)
        .unwrap();
    Local
        .from_local_datetime(&dt)
        .earliest()
        .unwrap()
        .timestamp() as f64
}

#[allow(clippy::too_many_arguments)]
/// A session `run` seconds old that has been in an attention or idle state for `wait` seconds.
pub fn session(
    sid: &str,
    title: &str,
    project: &str,
    state: S,
    run: f64,
    wait: f64,
    model: &str,
    detail: Option<&str>,
) -> Session {
    let now = now();
    Session {
        session_id: sid.into(),
        pid: 1,
        title: title.into(),
        project: project.into(),
        cwd: format!("/home/u/projects/{project}"),
        state,
        started_at: now - run,
        state_since: now
            - if state.attention() || state == S::Idle {
                wait
            } else {
                run
            },
        last_activity: None,
        model: Some(model.into()),
        detail: detail.map(Into::into),
        remote: false,
        experiment: false,
        model_mismatch: false,
        usage: Usage::default(),
    }
}

const OPUS: &str = "claude-opus-5-5";
const SONNET: &str = "claude-sonnet-5-5";

fn recent() -> Vec<RecentSession> {
    let now = now();
    let r = |id: &str, title: &str, project: &str, start: f64, end: f64, cost: f64| RecentSession {
        session_id: id.into(),
        title: title.into(),
        project: project.into(),
        started_at: start,
        ended_at: end,
        cost_usd: cost,
    };
    vec![
        r(
            "r1",
            "Checkout API refactor",
            "ops",
            now - 3600.0 - 18.0 * 60.0,
            now - 3600.0,
            0.97,
        ),
        r(
            "r2",
            "Fix ingress TLS",
            "ops-k8s",
            now - 3.0 * 3600.0 - 42.0 * 60.0,
            now - 3.0 * 3600.0,
            2.1,
        ),
    ]
}

pub fn limits() -> PlanLimits {
    let now = now();
    PlanLimits {
        session: Some(LimitWindow {
            used: 42.0,
            resets_at: Some(now + 2.0 * 3600.0 + 10.0 * 60.0),
        }),
        week: Some(LimitWindow {
            used: 18.0,
            resets_at: Some(now + 3.0 * 86400.0),
        }),
        updated_at: now - 20.0,
    }
}

pub fn totals() -> DailyTotals {
    DailyTotals {
        day: NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
        sessions: 7,
        input_tokens: 840_000,
        output_tokens: 400_000,
        cost_usd: 4.82,
        lines_added: 312,
        lines_removed: 40,
    }
}

/// Mark session `sid` as driven through Remote Control.
fn remote(mut snap: ActivitySnapshot, sid: &str) -> ActivitySnapshot {
    for s in snap.live.iter_mut().filter(|s| s.session_id == sid) {
        s.remote = true;
    }
    snap
}

/// Session `sid` was served by Sonnet although Opus was selected.
fn mismatch(mut snap: ActivitySnapshot, sid: &str) -> ActivitySnapshot {
    for s in snap.live.iter_mut().filter(|s| s.session_id == sid) {
        s.model = Some(SONNET.into());
        s.model_mismatch = true;
    }
    snap
}

fn snap(live: Vec<Session>, last_ended_at: Option<f64>) -> ActivitySnapshot {
    ActivitySnapshot::new(
        now(),
        live,
        recent(),
        totals(),
        last_ended_at,
        Some(limits()),
    )
}

/// Named scenarios: `dashboard`, `attention`, `many`, `empty`.
pub fn scenario(name: &str) -> ActivitySnapshot {
    let snap = base_scenario(name);
    match name {
        "many" => mismatch(snap, "c"), // served by another model than selected
        _ => snap,
    }
}

fn base_scenario(name: &str) -> ActivitySnapshot {
    let s = session;
    match name {
        "dashboard" => snap(
            vec![
                s(
                    "a",
                    "Turzx 3.5 IPS Claude stats",
                    "turzx",
                    S::Working,
                    4.0 * 60.0 + 12.0,
                    0.0,
                    OPUS,
                    None,
                ),
                s(
                    "b",
                    "Checkout API refactor",
                    "shop-api",
                    S::Working,
                    63.0,
                    0.0,
                    OPUS,
                    None,
                ),
                s(
                    "c",
                    "CSV export for reports",
                    "notes-app",
                    S::Working,
                    22.0,
                    0.0,
                    SONNET,
                    None,
                ),
            ],
            None,
        ),
        "attention" => snap(
            vec![
                s(
                    "b",
                    "Checkout API refactor",
                    "shop-api",
                    S::NeedsPermission,
                    600.0,
                    42.0,
                    OPUS,
                    Some("Bash"),
                ),
                s(
                    "a",
                    "Turzx 3.5 IPS Claude stats",
                    "turzx",
                    S::WaitingInput,
                    900.0,
                    185.0,
                    OPUS,
                    None,
                ),
                s(
                    "c",
                    "CSV export for reports",
                    "notes-app",
                    S::Working,
                    70.0,
                    0.0,
                    SONNET,
                    None,
                ),
            ],
            None,
        ),
        "many" => remote(
            snap(
                vec![
                    s(
                        "p",
                        "Checkout API refactor",
                        "shop-api",
                        S::NeedsPermission,
                        600.0,
                        42.0,
                        OPUS,
                        Some("Bash"),
                    ),
                    s(
                        "a",
                        "Turzx 3.5 IPS Claude stats",
                        "turzx",
                        S::Working,
                        300.0,
                        0.0,
                        OPUS,
                        None,
                    ),
                    s(
                        "b",
                        "CSV export for reports",
                        "notes-app",
                        S::Working,
                        200.0,
                        0.0,
                        OPUS,
                        None,
                    ),
                    s(
                        "c",
                        "Metrics dashboards",
                        "metrics",
                        S::Working,
                        100.0,
                        0.0,
                        OPUS,
                        None,
                    ),
                    s(
                        "d",
                        "Feature flags cleanup",
                        "flags",
                        S::Working,
                        50.0,
                        0.0,
                        OPUS,
                        None,
                    ),
                    s(
                        "e",
                        "Docs site redesign",
                        "docs-site",
                        S::Idle,
                        5000.0,
                        2280.0,
                        OPUS,
                        None,
                    ),
                ],
                None,
            ),
            "p", // answering from the phone
        ),
        "empty" => snap(vec![], Some(now() - 180.0)),
        other => panic!("unknown scenario {other}"),
    }
}

/// Render the reference screens to `out/*.png`; returns the written paths.
pub fn render_demo(out: &Path, opts: RenderOptions) -> std::io::Result<Vec<PathBuf>> {
    let r = Renderer::new(opts);
    std::fs::create_dir_all(out)?;
    let attention = scenario("attention");
    let images = [
        (
            "dashboard",
            r.dashboard(&scenario("dashboard"), true, false),
        ),
        ("attention", r.dashboard(&attention, true, false)),
        ("blink-a", r.dashboard(&attention, true, true)),
        ("blink-b", r.dashboard(&attention, false, false)),
        ("many", r.dashboard(&scenario("many"), true, false)),
        ("empty", r.dashboard(&scenario("empty"), true, false)),
        ("idle", r.idle(&scenario("empty"), (0, 0))),
    ];
    let mut paths = Vec::new();
    for (name, img) in images {
        let p = out.join(format!("{name}.png"));
        img.save_png(&p)?;
        paths.push(p);
    }
    Ok(paths)
}
