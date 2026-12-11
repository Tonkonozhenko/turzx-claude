//! Golden-image tests for the renderer.
//!
//! Regenerate after an intentional visual change with
//! `UPDATE_GOLDEN=1 cargo test -p turzx-claude --test render`
//! and review the PNGs in `tests/golden/` before committing.

use std::path::PathBuf;

use turzx::Canvas;
use turzx::diff::{TILE, area, dirty_rects};
use turzx_claude::model::{ActivitySnapshot, SessionState};
use turzx_claude::render::demo::{scenario, session};
use turzx_claude::render::renderer::{RenderOptions, Renderer};
use turzx_claude::render::theme as th;

fn check(name: &str, img: &Canvas) {
    assert_eq!((img.width(), img.height()), (th::WIDTH, th::HEIGHT));
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let path = dir.join(format!("{name}.png"));
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    if update || !path.exists() {
        std::fs::create_dir_all(&dir).unwrap();
        img.save_png(&path).unwrap();
        assert!(
            update,
            "golden image {name}.png was missing and has been created; review and re-run"
        );
        return;
    }
    let expected = Canvas::load_png(&path).unwrap();
    let (a, b) = (expected.rgb_bytes(), img.rgb_bytes());
    let differing = a
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.as_chunks::<3>().0.iter())
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 24))
        .count();
    // tolerate tiny anti-aliasing differences
    assert!(
        differing < 40,
        "{name}: {differing} pixels differ from golden"
    );
}

fn single(state: SessionState, detail: Option<&str>) -> ActivitySnapshot {
    let mut snap = scenario("dashboard");
    let title = "A session with a fairly long title that must be truncated";
    snap.live = vec![session(
        "x",
        title,
        "turzx",
        state,
        600.0,
        42.0,
        "claude-opus-5-5",
        detail,
    )];
    snap
}

fn r() -> Renderer {
    Renderer::default()
}

#[test]
fn card_per_state() {
    for state in [
        SessionState::Working,
        SessionState::NeedsPermission,
        SessionState::WaitingInput,
        SessionState::Idle,
    ] {
        let detail = (state == SessionState::NeedsPermission).then_some("Bash");
        check(
            &format!("card-{}", state.as_str()),
            &r().dashboard(&single(state, detail), true, false),
        );
    }
}

#[test]
fn figma_dashboard() {
    check(
        "dashboard",
        &r().dashboard(&scenario("dashboard"), true, false),
    );
}

#[test]
fn attention_blink_phases_differ_only_in_borders() {
    let snap = scenario("attention");
    let (a, b) = (
        r().dashboard(&snap, true, true),
        r().dashboard(&snap, false, false),
    );
    check("attention-steady", &r().dashboard(&snap, true, false));
    check("blink-a", &a);
    check("blink-b", &b);
    let changed = a
        .rgb_bytes()
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.rgb_bytes().as_chunks::<3>().0.iter())
        .filter(|(p, q)| p != q)
        .count();
    assert!(changed > 0 && (changed as f64) < 0.06 * f64::from(th::WIDTH * th::HEIGHT));
    // a blink toggle costs a few strips, far below a full frame
    assert!(area(&dirty_rects(Some(&a), &b, TILE)) < u64::from(th::WIDTH * th::HEIGHT) * 15 / 100);
}

#[test]
fn five_sessions_fit_without_overflow_row() {
    let mut snap = scenario("many");
    snap.live.truncate(5);
    check("five-sessions", &r().dashboard(&snap, true, false));
}

#[test]
fn six_sessions_show_more_row_and_keep_attention() {
    check(
        "six-sessions",
        &r().dashboard(&scenario("many"), true, false),
    );
}

#[test]
fn hide_cost_option() {
    let r = Renderer::new(RenderOptions {
        show_cost: false,
        privacy: false,
    });
    let snap = scenario("dashboard");
    assert!(!r.today_items(&snap).iter().any(|i| i.contains('$')));
    check("no-cost", &r.dashboard(&snap, true, false));
    check("idle-no-cost", &r.idle(&snap, (0, 0)));
}

#[test]
fn privacy_option_hides_titles() {
    let r = Renderer::new(RenderOptions {
        show_cost: true,
        privacy: true,
    });
    let snap = scenario("dashboard");
    let s = &snap.live[0];
    assert_eq!(r.title(s), s.project);
    assert!(!r.meta(s).contains(&s.project));
    check("privacy", &r.dashboard(&snap, true, false));
}

#[test]
fn empty_and_idle_views() {
    let snap = scenario("empty");
    check("empty", &r().dashboard(&snap, true, false));
    check("idle", &r().idle(&snap, (0, 0)));
    assert_ne!(r().idle(&snap, (4, -3)), r().idle(&snap, (0, 0)));
}

#[test]
fn without_plan_limits_footer_shows_today_and_recent_row() {
    let mut snap = scenario("dashboard");
    snap.limits = None;
    check("no-limits", &r().dashboard(&snap, true, false));
}

#[test]
fn clock_only_change_touches_header_only() {
    // no live sessions or countdowns: only the clock moves
    let mut snap = scenario("empty");
    snap.limits = None;
    let a = r().dashboard(&snap, true, false);
    snap.now += 60.0;
    snap.last_ended_at = snap.last_ended_at.map(|t| t + 60.0);
    let rects = dirty_rects(Some(&a), &r().dashboard(&snap, true, false), TILE);
    assert!(!rects.is_empty());
    assert!(
        rects.iter().all(|rect| rect.within(&th::HEADER)),
        "{rects:?}"
    );
}

/// Bytes of RGB565 payload to go from `a` to `b`.
fn upload_bytes(a: &ActivitySnapshot, b: &ActivitySnapshot) -> u64 {
    let (a, b) = (r().dashboard(a, true, false), r().dashboard(b, true, false));
    area(&dirty_rects(Some(&a), &b, TILE)) * 2
}

#[test]
fn swapped_cards_resend_no_backgrounds() {
    let mut a = scenario("dashboard");
    a.live[1].state = SessionState::WaitingInput;
    let mut b = a.clone();
    b.live.swap(0, 1);
    let two_cards = 2 * u64::from(th::WIDTH - 2 * th::PAD_X as u32) * th::CARD_H as u64;
    let bytes = upload_bytes(&a, &b);
    // tile bounding boxes still cover the text rows; rows of plain background are not sent
    assert!(bytes / 2 < two_cards * 70 / 100, "{bytes} bytes");
}

#[test]
fn permission_on_one_card_fits_300_ms() {
    let a = scenario("dashboard");
    let mut b = a.clone();
    b.live[0].state = SessionState::NeedsPermission;
    b.live[0].detail = Some("Bash".into());
    // ≈165 KB/s link: 300 ms is about 49 KB
    let bytes = upload_bytes(&a, &b);
    assert!(bytes <= 49_000, "{bytes} bytes");
}

#[test]
fn remote_icon_precedes_title_on_cards_and_rows() {
    let mut snap = single(SessionState::WaitingInput, None);
    snap.live[0].remote = true;
    check("card-remote", &r().dashboard(&snap, true, false));
    let local = single(SessionState::WaitingInput, None);
    assert_ne!(
        r().dashboard(&snap, true, false),
        r().dashboard(&local, true, false)
    );
    // privacy mode keeps the icon: it reveals no text
    let private = Renderer::new(RenderOptions {
        show_cost: true,
        privacy: true,
    });
    assert_ne!(
        private.dashboard(&snap, true, false),
        private.dashboard(&local, true, false)
    );
    // compact rows: session "p" of the `many` scenario is remote (see six-sessions.png)
    assert!(scenario("many").live.iter().any(|s| s.remote));
}

#[test]
fn experiment_tag_ends_card_meta_line() {
    let mut snap = single(SessionState::NeedsPermission, Some("Bash"));
    snap.live[0].experiment = true;
    let s = &snap.live[0];
    assert!(r().meta(s).ends_with("Bash · EXP"));
    let private = Renderer::new(RenderOptions {
        show_cost: true,
        privacy: true,
    });
    assert!(private.meta(s).ends_with(" · EXP"));
    check("card-experiment", &r().dashboard(&snap, true, false));
}

#[test]
fn model_mismatch_icon_precedes_compact_title() {
    // session "c" of the `many` scenario has a mismatch (see six-sessions.png)
    let snap = scenario("many");
    assert!(snap.live.iter().any(|s| s.model_mismatch));
    let mut plain = snap.clone();
    for s in &mut plain.live {
        s.model_mismatch = false;
    }
    // red pixels where compact titles start (x 36..48); permission red sits further right
    let red = |img: &Canvas| {
        (36..48)
            .flat_map(|x| (th::SESSIONS_TOP as u32..th::SESSIONS.y1).map(move |y| (x, y)))
            .filter(|&(x, y)| img.pixel(x, y) == th::LIMIT_HIGH)
            .count()
    };
    // no borders: the permission row's attention border is red too
    assert!(red(&r().dashboard(&snap, false, false)) > 0);
    assert_eq!(red(&r().dashboard(&plain, false, false)), 0);
}

#[test]
fn model_mismatch_marks_served_model() {
    let mut snap = single(SessionState::Working, None);
    snap.live[0].model = Some("claude-sonnet-5-5".into());
    snap.live[0].model_mismatch = true;
    let s = &snap.live[0];
    assert!(r().meta(s).contains("! sonnet"));
    let private = Renderer::new(RenderOptions {
        show_cost: true,
        privacy: true,
    });
    assert!(private.meta(s).contains("! sonnet"));
    check("card-model-mismatch", &r().dashboard(&snap, true, false));
}
