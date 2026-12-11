//! Draws the dashboard and idle screens.
//!
//! Coordinates follow the reference design, whose boxes have inclusive ends; `+ 1.0` on a right or
//! bottom edge converts them to the canvas's exclusive edges.

use chrono::{Datelike, Local, TimeZone};
use turzx::{Canvas, HAlign, Rgb, VAlign};

use super::format::{fmt_duration, fmt_elapsed, fmt_reset, fmt_tokens, hhmm, model_short};
use super::theme::{self as th, Face, font};
use crate::model::{ActivitySnapshot, Session, SessionState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    pub show_cost: bool,
    pub privacy: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            show_cost: true,
            privacy: false,
        }
    }
}

type Run = (String, Rgb);

fn run(t: impl Into<String>, c: Rgb) -> Run {
    (t.into(), c)
}

/// Claude Code's startup mascot, decoded from its quadrant-block banner: one row per half text
/// line, `#` = lit. Anthropic artwork, not covered by this project's licence (see NOTICE).
pub const MASCOT: [&str; 5] = [
    "...############...",
    "...##.######.##...",
    ".################.",
    "...############...",
    "....#.#....#.#....",
];

/// Mascot size with cells of `px` x `py`.
pub fn mascot_size(px: f32, py: f32) -> (f32, f32) {
    (MASCOT[0].len() as f32 * px, MASCOT.len() as f32 * py)
}

/// Draw the mascot left-aligned and vertically centred on `y_mid`; returns its width.
pub fn draw_mascot(c: &mut Canvas, x: f32, y_mid: f32, px: f32, py: f32, color: Rgb) -> f32 {
    draw_bitmap(c, &MASCOT, x, y_mid, px, py, color)
}

/// Remote Control marker, "((•))": a session driven from another device.
pub const REMOTE_ICON: [&str; 9] = [
    ".#.........#.",
    "#..#.....#..#",
    "#.#.......#.#",
    "#.#..###..#.#",
    "#.#..###..#.#",
    "#.#..###..#.#",
    "#.#.......#.#",
    "#..#.....#..#",
    ".#.........#.",
];

/// Warning triangle with a cut-out `!`, for a model mismatch on compact rows.
pub const WARN_ICON: [&str; 9] = [
    ".....#.....",
    "....###....",
    "....#.#....",
    "...##.##...",
    "...##.##...",
    "..###.###..",
    "..#######..",
    ".####.####.",
    "###########",
];

/// Draw a one-bit bitmap (`#` = lit) with cells of `px` x `py`, left-aligned and vertically
/// centred on `y_mid`; returns its width.
pub fn draw_bitmap(
    c: &mut Canvas,
    rows: &[&str],
    x: f32,
    y_mid: f32,
    px: f32,
    py: f32,
    color: Rgb,
) -> f32 {
    let (w, h) = (rows[0].len() as f32 * px, rows.len() as f32 * py);
    let top = y_mid - (h / 2.0).floor();
    for (r, row) in rows.iter().enumerate() {
        for (col, cell) in row.bytes().enumerate() {
            if cell == b'#' {
                let (x0, y0) = (x + col as f32 * px, top + r as f32 * py);
                c.fill_rect(x0, y0, x0 + px, y0 + py, color);
            }
        }
    }
    w
}

fn width(face: Face, size: f32, t: &str) -> f32 {
    font(face).width(size, t)
}

fn truncate(face: Face, size: f32, t: &str, max_w: f32) -> String {
    font(face).truncate(size, t, max_w)
}

#[allow(clippy::too_many_arguments)]
fn text(
    c: &mut Canvas,
    face: Face,
    size: f32,
    x: f32,
    y: f32,
    h: HAlign,
    t: &str,
    color: Rgb,
) -> f32 {
    c.text(font(face), size, x, y, h, VAlign::Middle, t, color)
}

fn runs_width(runs: &[Run], face: Face, size: f32) -> f32 {
    runs.iter().map(|(t, _)| width(face, size, t)).sum()
}

/// Coloured runs left-aligned on midline `y`, truncated with an ellipsis at `max_w`.
fn draw_runs(
    c: &mut Canvas,
    mut x: f32,
    y: f32,
    runs: &[Run],
    face: Face,
    size: f32,
    max_w: Option<f32>,
) {
    let mut remaining = max_w.unwrap_or(f32::INFINITY);
    for (t, color) in runs {
        let w = width(face, size, t);
        if w > remaining {
            text(
                c,
                face,
                size,
                x,
                y,
                HAlign::Left,
                &truncate(face, size, t, remaining),
                *color,
            );
            return;
        }
        text(c, face, size, x, y, HAlign::Left, t, *color);
        x += w;
        remaining -= w;
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Renderer {
    pub opts: RenderOptions,
}

impl Renderer {
    pub fn new(opts: RenderOptions) -> Renderer {
        Renderer { opts }
    }

    /// Main view. `borders` draws the coloured border on attention cards, `frame` the outer
    /// attention frame; the blink controller toggles both while pulsing.
    pub fn dashboard(&self, snap: &ActivitySnapshot, borders: bool, frame: bool) -> Canvas {
        let mut c = Canvas::new(th::WIDTH, th::HEIGHT, th::BG_BASE);
        self.header(&mut c, snap);
        self.sessions(&mut c, snap, borders);
        if snap.limits.is_some() {
            self.today_row(&mut c, snap);
            self.limits_footer(&mut c, snap);
        } else {
            self.recent(&mut c, snap);
            self.footer(&mut c, snap);
        }
        if frame && let Some(first) = snap.attention().first() {
            let color = th::state_color(first.state);
            c.stroke_rect(
                0.0,
                0.0,
                th::WIDTH as f32,
                th::HEIGHT as f32,
                th::FRAME_W,
                color,
            );
        }
        c
    }

    /// Dimmed clock screen; `shift` moves everything a few pixels against burn-in.
    pub fn idle(&self, snap: &ActivitySnapshot, shift: (i32, i32)) -> Canvas {
        let mut c = Canvas::new(th::WIDTH, th::HEIGHT, th::BG_BASE);
        let (dx, dy) = (shift.0 as f32, shift.1 as f32);
        let cx = (th::WIDTH / 2) as f32 + dx;
        let label = "CLAUDE · idle";
        let mw = mascot_size(2.0, 4.0).0;
        let bx = cx - ((mw + 10.0 + width(Face::MonoBold, 15.0, label).floor()) / 2.0).floor();
        draw_mascot(&mut c, bx, 52.0 + dy, 2.0, 4.0, th::ACCENT_CLAUDE);
        text(
            &mut c,
            Face::MonoBold,
            15.0,
            bx + mw + 10.0,
            52.0 + dy,
            HAlign::Left,
            label,
            th::ACCENT_CLAUDE,
        );
        let now = Local
            .timestamp_opt(snap.now.floor() as i64, 0)
            .single()
            .unwrap_or_else(Local::now);
        text(
            &mut c,
            Face::MonoBold,
            112.0,
            cx,
            126.0 + dy,
            HAlign::Center,
            &now.format("%H:%M").to_string(),
            th::TEXT_PRIMARY,
        );
        let date = format!("{}, {} {}", now.format("%A"), now.day(), now.format("%B"));
        text(
            &mut c,
            Face::InterRegular,
            18.0,
            cx,
            198.0 + dy,
            HAlign::Center,
            &date,
            th::TEXT_MUTED,
        );

        let mut runs: Vec<Run> = Vec::new();
        for (i, item) in self.today_runs(snap).into_iter().enumerate() {
            if i > 0 {
                runs.push(run("   ", th::TEXT_MUTED));
            }
            runs.extend(item);
        }
        let w = runs_width(&runs, Face::MonoRegular, 16.0);
        draw_runs(
            &mut c,
            cx - w / 2.0,
            240.0 + dy,
            &runs,
            Face::MonoRegular,
            16.0,
            None,
        );
        if snap.limits.is_some() {
            let lruns = self.limits_runs(snap);
            let w = runs_width(&lruns, Face::MonoRegular, 15.0);
            draw_runs(
                &mut c,
                cx - w / 2.0,
                272.0 + dy,
                &lruns,
                Face::MonoRegular,
                15.0,
                None,
            );
        }
        if let Some(r) = snap.recent.first() {
            let title = if self.opts.privacy {
                &r.project
            } else {
                &r.title
            };
            let last = format!(
                "Last: {title} · {} · {}",
                fmt_duration(r.duration()),
                hhmm(r.ended_at)
            );
            let ly = if snap.limits.is_some() { 300.0 } else { 272.0 };
            let t = truncate(Face::InterRegular, 15.0, &last, (th::WIDTH - 40) as f32);
            text(
                &mut c,
                Face::InterRegular,
                15.0,
                cx,
                ly + dy,
                HAlign::Center,
                &t,
                th::TEXT_DIM,
            );
        }
        c
    }

    // ---- sections -------------------------------------------------------------
    fn header(&self, c: &mut Canvas, snap: &ActivitySnapshot) {
        use SessionState as S;
        let y = th::HEADER_Y;
        let mut x = th::PAD_X;
        x += draw_mascot(c, x, y, 2.0, 3.0, th::ACCENT_CLAUDE) + 7.0;
        text(
            c,
            Face::MonoBold,
            14.0,
            x,
            y,
            HAlign::Left,
            "CLAUDE",
            th::ACCENT_CLAUDE,
        );
        x += width(Face::MonoBold, 14.0, "CLAUDE").floor() + 16.0;

        let perm = snap.count(S::NeedsPermission);
        let waiting = perm + snap.count(S::WaitingInput);
        let working = snap.count(S::Working);
        let wait_dot = th::state_color(if perm > 0 {
            S::NeedsPermission
        } else {
            S::WaitingInput
        });
        let counters = [
            (
                th::state_color(S::Working),
                format!("{working} working"),
                th::TEXT_MUTED,
            ),
            (
                wait_dot,
                format!("{waiting} waiting"),
                if waiting > 0 {
                    th::TEXT_PRIMARY
                } else {
                    th::TEXT_MUTED
                },
            ),
        ];
        for (dot, label, color) in counters {
            c.fill_ellipse(x, y - 4.0, x + 9.0, y + 5.0, dot);
            x += 13.0;
            text(
                c,
                Face::InterMedium,
                14.0,
                x,
                y,
                HAlign::Left,
                &label,
                color,
            );
            x += width(Face::InterMedium, 14.0, &label).floor() + 16.0;
        }
        let clock = hhmm(snap.now);
        text(
            c,
            Face::MonoBold,
            20.0,
            th::WIDTH as f32 - th::PAD_X,
            y,
            HAlign::Right,
            &clock,
            th::TEXT_PRIMARY,
        );
    }

    fn sessions(&self, c: &mut Canvas, snap: &ActivitySnapshot, borders: bool) {
        let live = &snap.live;
        let cx = (th::WIDTH / 2) as f32;
        if live.is_empty() {
            let mid = ((th::SESSIONS_TOP as u32 + th::SESSIONS.y1) / 2) as f32;
            text(
                c,
                Face::InterSemiBold,
                19.0,
                cx,
                mid - 12.0,
                HAlign::Center,
                "No live sessions",
                th::TEXT_MUTED,
            );
            if let Some(ended) = snap.last_ended_at {
                let t = format!("last session ended {} ago", fmt_duration(snap.now - ended));
                text(
                    c,
                    Face::InterRegular,
                    15.0,
                    cx,
                    mid + 14.0,
                    HAlign::Center,
                    &t,
                    th::TEXT_DIM,
                );
            }
            return;
        }
        if live.len() <= th::CARD_SLOTS {
            for (i, s) in live.iter().enumerate() {
                self.card(
                    c,
                    s,
                    th::SESSIONS_TOP + i as f32 * (th::CARD_H + th::CARD_GAP),
                    snap.now,
                    borders,
                );
            }
            return;
        }
        // compact list; attention sessions come first so they are always visible
        let (shown, more) = if live.len() <= th::COMPACT_SLOTS {
            (&live[..], 0)
        } else {
            (
                &live[..th::COMPACT_SLOTS - 1],
                live.len() - (th::COMPACT_SLOTS - 1),
            )
        };
        let mut y = th::SESSIONS_TOP;
        for s in shown {
            self.compact(c, s, y, snap.now, borders);
            y += th::COMPACT_H + th::COMPACT_GAP;
        }
        if more > 0 {
            let mid = y + (th::COMPACT_H / 2.0).floor();
            text(
                c,
                Face::InterMedium,
                15.0,
                cx,
                mid,
                HAlign::Center,
                &format!("+{more} more"),
                th::TEXT_MUTED,
            );
        }
    }

    /// State pill right-aligned at `right`; returns its left x.
    fn pill(&self, c: &mut Canvas, state: SessionState, right: f32, top: f32) -> f32 {
        let label = th::state_label(state);
        let color = th::state_color(state);
        let w = width(Face::MonoBold, 13.0, label).floor() + 14.0;
        let left = right - w;
        c.fill_rounded_rect(
            left,
            top,
            right + 1.0,
            top + 22.0,
            5.0,
            color.mix(th::BG_SURFACE, 0.2),
        );
        text(
            c,
            Face::MonoBold,
            13.0,
            left + 7.0,
            top + 11.0,
            HAlign::Left,
            label,
            color,
        );
        left
    }

    #[allow(clippy::too_many_arguments)]
    fn card_frame(
        &self,
        c: &mut Canvas,
        s: &Session,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        borders: bool,
    ) {
        // untinted: a state change repaints only the bar, pill, texts and border
        c.fill_rounded_rect(x0, y0, x1 + 1.0, y1 + 1.0, 9.0, th::BG_SURFACE);
        if s.attention() && borders {
            let color = th::state_color(s.state);
            c.stroke_rounded_rect(x0, y0, x1 + 1.0, y1 + 1.0, 9.0, 2.0, color);
        }
    }

    /// Title on midline `y`, after the warning icon (`warn`) and the remote icon when Remote
    /// Control is connected.
    #[allow(clippy::too_many_arguments)]
    fn title_line(
        &self,
        c: &mut Canvas,
        s: &Session,
        x: f32,
        y: f32,
        size: f32,
        max_w: f32,
        icon_cell: f32,
        warn: bool,
    ) {
        let (mut x, mut max_w) = (x, max_w);
        if warn {
            let w = draw_bitmap(c, &WARN_ICON, x, y, icon_cell, icon_cell, th::LIMIT_HIGH) + 6.0;
            x += w;
            max_w -= w;
        }
        if s.remote {
            let w = draw_bitmap(c, &REMOTE_ICON, x, y, icon_cell, icon_cell, th::TEXT_MUTED) + 6.0;
            x += w;
            max_w -= w;
        }
        let title = truncate(Face::InterSemiBold, size, self.title(s), max_w);
        text(
            c,
            Face::InterSemiBold,
            size,
            x,
            y,
            HAlign::Left,
            &title,
            th::TEXT_PRIMARY,
        );
    }

    pub fn title<'a>(&self, s: &'a Session) -> &'a str {
        if self.opts.privacy {
            &s.project
        } else {
            &s.title
        }
    }

    fn meta_runs(&self, s: &Session) -> Vec<Run> {
        let mut parts: Vec<Run> = Vec::new();
        if !self.opts.privacy {
            parts.push(run(&s.project, th::project_color(&s.project)));
        }
        if let Some(m) = &s.model {
            let name = model_short(m);
            if s.model_mismatch {
                // the served model differs from the selected one
                parts.push(run(format!("! {name}"), th::LIMIT_HIGH));
            } else {
                let color = th::model_color(&name).unwrap_or(th::TEXT_MUTED);
                parts.push(run(name, color));
            }
        }
        // tool awaiting permission, "question", or running background tasks
        if let Some(d) = &s.detail {
            parts.push(run(d, th::TEXT_PRIMARY));
        }
        // last, so a narrow card cuts it before the detail
        if s.experiment {
            parts.push(run("EXP", th::TEXT_MUTED));
        }
        let mut runs = Vec::new();
        for (i, p) in parts.into_iter().enumerate() {
            if i > 0 {
                runs.push(run(" · ", th::TEXT_DIM));
            }
            runs.push(p);
        }
        runs
    }

    /// Plain text of the card's meta line.
    pub fn meta(&self, s: &Session) -> String {
        self.meta_runs(s).into_iter().map(|(t, _)| t).collect()
    }

    fn card(&self, c: &mut Canvas, s: &Session, y: f32, now: f64, borders: bool) {
        let (x0, x1) = (th::PAD_X, th::WIDTH as f32 - th::PAD_X - 1.0);
        self.card_frame(c, s, x0, y, x1, y + th::CARD_H - 1.0, borders);
        let color = th::state_color(s.state);
        c.fill_rounded_rect(
            x0 + 8.0,
            y + 10.0,
            x0 + 13.0,
            y + th::CARD_H - 10.0,
            2.0,
            color,
        );

        let right = x1 - 12.0;
        let pill_left = self.pill(c, s.state, right, y + 9.0);
        let elapsed = fmt_elapsed(s, now);
        let ecolor = if s.attention() {
            color
        } else {
            th::TEXT_PRIMARY
        };
        text(
            c,
            Face::MonoRegular,
            17.0,
            right,
            y + 44.0,
            HAlign::Right,
            &elapsed,
            ecolor,
        );
        let col_left = pill_left.min(right - width(Face::MonoRegular, 17.0, &elapsed).floor());

        let tx = x0 + 24.0;
        let max_w = col_left - 12.0 - tx;
        self.title_line(c, s, tx, y + 21.0, 19.0, max_w, 2.0, false);
        draw_runs(
            c,
            tx,
            y + 44.0,
            &self.meta_runs(s),
            Face::InterRegular,
            15.0,
            Some(max_w),
        );
    }

    fn compact(&self, c: &mut Canvas, s: &Session, y: f32, now: f64, borders: bool) {
        let (x0, x1) = (th::PAD_X, th::WIDTH as f32 - th::PAD_X - 1.0);
        let h = th::COMPACT_H;
        self.card_frame(c, s, x0, y, x1, y + h - 1.0, borders);
        let color = th::state_color(s.state);
        c.fill_rounded_rect(x0 + 8.0, y + 7.0, x0 + 13.0, y + h - 7.0, 2.0, color);
        let right = x1 - 10.0;
        let elapsed = fmt_elapsed(s, now);
        let ecolor = if s.attention() {
            color
        } else {
            th::TEXT_PRIMARY
        };
        let mid = y + (h / 2.0).floor();
        text(
            c,
            Face::MonoRegular,
            16.0,
            right,
            mid,
            HAlign::Right,
            &elapsed,
            ecolor,
        );
        let ew = width(Face::MonoRegular, 16.0, &elapsed).floor();
        let pill_left = self.pill(c, s.state, right - ew - 8.0, y + ((h - 21.0) / 2.0).floor());
        let tx = x0 + 24.0;
        self.title_line(
            c,
            s,
            tx,
            mid,
            17.0,
            pill_left - 10.0 - tx,
            1.5,
            s.model_mismatch,
        );
    }

    fn recent(&self, c: &mut Canvas, snap: &ActivitySnapshot) {
        let y = th::RECENT_Y;
        let Some(r) = snap.recent.first() else {
            text(
                c,
                Face::InterRegular,
                15.0,
                th::PAD_X,
                y,
                HAlign::Left,
                "No finished sessions yet",
                th::TEXT_DIM,
            );
            return;
        };
        text(
            c,
            Face::InterSemiBold,
            15.0,
            th::PAD_X + 2.0,
            y,
            HAlign::Left,
            "✓",
            th::TEXT_DIM,
        );
        let mut meta = vec![run(
            format!("{} · {}", fmt_duration(r.duration()), hhmm(r.ended_at)),
            th::TEXT_DIM,
        )];
        if !self.opts.privacy {
            meta.splice(
                0..0,
                [
                    run(&r.project, th::project_color(&r.project)),
                    run(" · ", th::TEXT_DIM),
                ],
            );
        }
        let right = th::WIDTH as f32 - th::PAD_X;
        let meta_w = runs_width(&meta, Face::MonoRegular, 13.0);
        draw_runs(c, right - meta_w, y, &meta, Face::MonoRegular, 13.0, None);
        let tx = th::PAD_X + 24.0;
        let max_w = right - meta_w.floor() - 14.0 - tx;
        let title = if self.opts.privacy {
            &r.project
        } else {
            &r.title
        };
        let t = truncate(Face::InterRegular, 15.0, title, max_w);
        text(
            c,
            Face::InterRegular,
            15.0,
            tx,
            y,
            HAlign::Left,
            &t,
            th::TEXT_MUTED,
        );
    }

    fn today_runs(&self, snap: &ActivitySnapshot) -> Vec<Vec<Run>> {
        let t = &snap.totals;
        let mut items = vec![
            vec![run(format!("{} sess", t.sessions), th::TEXT_PRIMARY)],
            vec![run(
                format!("{} tok", fmt_tokens(t.tokens())),
                th::STAT_TOKENS,
            )],
        ];
        if self.opts.show_cost {
            items.push(vec![run(format!("${:.2}", t.cost_usd), th::STAT_COST)]);
        }
        items.push(vec![
            run(format!("+{}", t.lines_added), th::STAT_ADDED),
            run(" ", th::TEXT_PRIMARY),
            run(format!("−{}", t.lines_removed), th::STAT_REMOVED), // typographic minus
        ]);
        items
    }

    /// Plain text of each "today" item.
    pub fn today_items(&self, snap: &ActivitySnapshot) -> Vec<String> {
        self.today_runs(snap)
            .into_iter()
            .map(|item| item.into_iter().map(|(t, _)| t).collect())
            .collect()
    }

    /// TODAY stats as a plain row (used when the footer shows plan limits).
    fn today_row(&self, c: &mut Canvas, snap: &ActivitySnapshot) {
        let y = th::RECENT_Y;
        text(
            c,
            Face::MonoBold,
            12.0,
            th::PAD_X + 10.0,
            y,
            HAlign::Left,
            "TODAY",
            th::TEXT_DIM,
        );
        let left = th::PAD_X + 10.0 + width(Face::MonoBold, 12.0, "TODAY");
        self.spread(c, snap, left, th::WIDTH as f32 - th::PAD_X - 11.0, y);
    }

    fn spread(&self, c: &mut Canvas, snap: &ActivitySnapshot, left: f32, right: f32, y: f32) {
        let items = self.today_runs(snap);
        let widths: Vec<f32> = items
            .iter()
            .map(|i| runs_width(i, Face::MonoRegular, 16.0))
            .collect();
        let gap = (right - left - widths.iter().sum::<f32>()) / items.len() as f32;
        let mut x = left + gap;
        for (item, w) in items.iter().zip(widths) {
            draw_runs(c, x, y, item, Face::MonoRegular, 16.0, None);
            x += w + gap;
        }
    }

    fn limits_runs(&self, snap: &ActivitySnapshot) -> Vec<Run> {
        let Some(lim) = &snap.limits else {
            return Vec::new();
        };
        let mut runs = Vec::new();
        for (label, w) in [("5h ", &lim.session), ("week ", &lim.week)] {
            let Some(w) = w else { continue };
            if !runs.is_empty() {
                runs.push(run("   ", th::TEXT_DIM));
            }
            runs.push(run(label, th::TEXT_DIM));
            runs.push(run(format!("{:.0}%", w.used), th::limit_color(w.used)));
            if w.resets_at.is_some() && label == "5h " {
                runs.push(run(
                    format!(" · resets {}", fmt_reset(w.resets_at, snap.now)),
                    th::TEXT_DIM,
                ));
            }
        }
        runs
    }

    fn limit_bar(&self, c: &mut Canvas, x0: f32, x1: f32, y: f32, h: f32, used: Option<f64>) {
        let r = (h / 2.0).floor();
        c.fill_rounded_rect(x0, y, x1 + 1.0, y + h, r, th::BG_SURFACE_RAISED);
        if let Some(u) = used.filter(|u| *u > 0.0) {
            let fill_x = x0 + h.max((x1 - x0) * (u.min(100.0) as f32) / 100.0);
            c.fill_rounded_rect(x0, y, fill_x + 1.0, y + h, r, th::limit_color(u));
        }
    }

    /// Plan usage: the 5-hour session window large, the weekly window small.
    fn limits_footer(&self, c: &mut Canvas, snap: &ActivitySnapshot) {
        let Some(lim) = &snap.limits else { return };
        let (x0, x1) = (th::PAD_X, th::WIDTH as f32 - th::PAD_X - 1.0);
        let y0 = th::FOOTER_TOP;
        c.fill_rounded_rect(x0, y0, x1 + 1.0, y0 + th::FOOTER_H, 8.0, th::BG_SURFACE);
        let mid = y0 + (th::FOOTER_H / 2.0).floor();
        let (top, bar_y) = (y0 + 11.0, y0 + 23.0);

        // session (5h): big percentage + wide bar
        let s = &lim.session;
        let pct = s
            .as_ref()
            .map_or("—".to_string(), |s| format!("{:.0}%", s.used));
        let pcolor = s.as_ref().map_or(th::TEXT_DIM, |s| th::limit_color(s.used));
        text(
            c,
            Face::MonoBold,
            24.0,
            x0 + 10.0,
            mid + 1.0,
            HAlign::Left,
            &pct,
            pcolor,
        );
        let sx0 = x0 + 10.0 + width(Face::MonoBold, 24.0, "100%") + 8.0;
        let sx1 = x0 + 296.0;
        text(
            c,
            Face::MonoBold,
            11.0,
            sx0,
            top,
            HAlign::Left,
            "SESSION · 5H",
            th::TEXT_DIM,
        );
        if let Some(w) = s
            && w.resets_at.is_some()
        {
            let t = format!("resets {}", fmt_reset(w.resets_at, snap.now));
            text(
                c,
                Face::MonoRegular,
                12.0,
                sx1,
                top,
                HAlign::Right,
                &t,
                th::TEXT_MUTED,
            );
        }
        self.limit_bar(c, sx0, sx1, bar_y, 9.0, s.as_ref().map(|s| s.used));

        // week: label + small percentage + thin bar
        let (wx0, wx1) = (x0 + 314.0, x1 - 10.0);
        text(
            c,
            Face::MonoBold,
            11.0,
            wx0,
            top,
            HAlign::Left,
            "WEEK",
            th::TEXT_DIM,
        );
        if let Some(w) = &lim.week {
            text(
                c,
                Face::MonoBold,
                13.0,
                wx1,
                top,
                HAlign::Right,
                &format!("{:.0}%", w.used),
                th::limit_color(w.used),
            );
        }
        self.limit_bar(
            c,
            wx0,
            wx1,
            bar_y + 2.0,
            6.0,
            lim.week.as_ref().map(|w| w.used),
        );
    }

    fn footer(&self, c: &mut Canvas, snap: &ActivitySnapshot) {
        let (x0, x1) = (th::PAD_X, th::WIDTH as f32 - th::PAD_X - 1.0);
        let y0 = th::FOOTER_TOP;
        c.fill_rounded_rect(x0, y0, x1 + 1.0, y0 + th::FOOTER_H, 8.0, th::BG_SURFACE);
        let mid = y0 + (th::FOOTER_H / 2.0).floor();
        text(
            c,
            Face::MonoBold,
            12.0,
            x0 + 10.0,
            mid,
            HAlign::Left,
            "TODAY",
            th::TEXT_DIM,
        );
        let left = x0 + 10.0 + width(Face::MonoBold, 12.0, "TODAY");
        self.spread(c, snap, left, x1 - 10.0, mid);
    }
}
