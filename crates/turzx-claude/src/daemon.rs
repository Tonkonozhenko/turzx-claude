//! Main loop: track activity, render, push changed pixels, survive unplugging.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use turzx::diff::{TILE, area, bands, dirty_rects};
use turzx::port::Selector;
use turzx::{Canvas, DeviceError, Display, Orientation, RevA, Tone};

use crate::blink::{BlinkController, Frame, Mode};
use crate::claude::events::{EventTail, MAX_LOG_BYTES, rotate_if_large};
use crate::claude::registry::read_registry;
use crate::config::Config;
use crate::input::{InputActivity, create_input_activity, wall_clock};
use crate::model::ActivitySnapshot;
use crate::power::{PowerState, create_power_state};
use crate::render::renderer::{RenderOptions, Renderer};
use crate::render::theme;
use crate::tracker::Tracker;

/// Render and blink cadence.
pub const TICK: f64 = 0.25;
/// Registry poll; hook events trigger an immediate refresh.
pub const SNAPSHOT_EVERY: f64 = 1.0;
pub const RECONNECT_EVERY: f64 = 3.0;
/// Payload per upload batch: about 50 ms of link time, the longest a newer state waits.
pub const BAND_BYTES: usize = 8 * 1024;
/// Abandoned frames in a row before one is sent to the end anyway.
pub const MAX_PREEMPTIONS: u32 = 3;
/// Wait granularity between ticks: signals and new hook events are noticed this fast.
pub const POLL: Duration = Duration::from_millis(25);
/// A pause between steps longer than this is taken for a sleep: redraw everything.
pub const RESUME_GAP: f64 = 30.0;

pub struct Daemon<D: Display> {
    pub cfg: Config,
    pub display: D,
    pub tracker: Tracker,
    pub tail: EventTail,
    pub renderer: Renderer,
    pub blink: BlinkController,
    pub power: Option<PowerState>,
    /// The screen was turned off for a system sleep that is not over yet.
    asleep: bool,
    seen_resumes: u64,
    last_step: Option<f64>,
    /// What the panel shows now; `None` until a full frame went out.
    shadow: Option<Canvas>,
    /// The last push stopped early for newer events; the next step should follow at once.
    behind: bool,
    preempt_streak: u32,
    brightness: Option<u8>,
    snap: Option<ActivitySnapshot>,
    snap_at: f64,
    next_connect: f64,
    last_error: Option<String>,
}

impl<D: Display> Daemon<D> {
    pub fn new(
        cfg: Config,
        display: D,
        tracker: Tracker,
        tail: EventTail,
        input: Option<InputActivity>,
        power: Option<PowerState>,
    ) -> Self {
        let renderer = Renderer::new(RenderOptions {
            show_cost: cfg.show_cost,
            privacy: cfg.privacy,
        });
        let blink = BlinkController::new(cfg.clone(), input);
        Daemon {
            cfg,
            display,
            tracker,
            tail,
            renderer,
            blink,
            seen_resumes: power.as_ref().map_or(0, PowerState::resumes),
            power,
            asleep: false,
            last_step: None,
            shadow: None,
            behind: false,
            preempt_streak: 0,
            brightness: None,
            snap: None,
            snap_at: 0.0,
            next_connect: 0.0,
            last_error: None,
        }
    }

    /// One tick: update the model, compose, push to the screen if connected.
    pub fn step(&mut self, now: f64) -> Frame {
        let events = self.tail.read();
        if !events.is_empty() {
            self.tracker.apply_events(&events);
        }
        if self.snap.is_none() || !events.is_empty() || now - self.snap_at >= SNAPSHOT_EVERY {
            self.snap = Some(self.tracker.snapshot(now));
            self.snap_at = now;
        }
        let asleep = self.sleep_or_wake(now);
        let snap = self.snap.as_ref().expect("set above");
        let frame = self.blink.frame(snap, now);
        if asleep {
            return frame;
        }
        let img = match frame.mode {
            Mode::Idle => self.renderer.idle(snap, frame.shift),
            Mode::Dashboard => self.renderer.dashboard(snap, frame.borders, frame.outer),
        };
        self.ensure_connected(now);
        if self.display.connected() {
            self.push(img, frame.brightness, now);
        }
        frame
    }

    /// Follow system sleep: turn the screen off before it, redraw everything after it.
    /// Returns whether the computer is going to sleep (draw nothing then).
    fn sleep_or_wake(&mut self, now: f64) -> bool {
        let paused = self.last_step.map_or(0.0, |t| now - t);
        self.last_step = Some(now);
        let mut woke = paused > RESUME_GAP;
        if let Some(p) = &self.power {
            let resumes = p.resumes();
            woke |= resumes != self.seen_resumes;
            self.seen_resumes = resumes;
            if p.sleeping() {
                if !self.asleep {
                    self.asleep = true;
                    if self.display.connected() {
                        let _ = self.display.screen_off(); // USB may already be gone
                    }
                    self.display.close();
                    self.behind = false;
                    self.preempt_streak = 0;
                    log::info!("screen off for system sleep");
                }
                p.confirm_off();
                return true;
            }
        }
        if self.asleep || woke {
            if self.asleep {
                log::info!("system awake: redrawing the screen");
            } else {
                log::info!("paused for {paused:.0}s: redrawing the screen");
            }
            self.asleep = false;
            self.shadow = None;
            self.brightness = None;
            self.next_connect = 0.0;
        }
        false
    }

    fn sleep_requested(&self) -> bool {
        self.power.as_ref().is_some_and(PowerState::sleeping)
    }

    fn ensure_connected(&mut self, now: f64) {
        if self.display.connected() || now < self.next_connect {
            return;
        }
        self.next_connect = now + RECONNECT_EVERY;
        if let Err(e) = self.display.open() {
            let msg = e.to_string();
            if self.last_error.as_deref() != Some(&msg) {
                // don't spam the journal every 3 s
                match e {
                    DeviceError::Permission(_) => log::error!("screen: {msg}"),
                    _ => log::warn!("screen: {msg}"),
                }
                self.last_error = Some(msg);
            }
            return;
        }
        let (w, h) = self.display.size();
        if (w, h) != (theme::WIDTH, theme::HEIGHT) {
            log::error!(
                "screen: unexpected size {w}x{h}, need {}x{}",
                theme::WIDTH,
                theme::HEIGHT
            );
            self.display.close();
            return;
        }
        self.last_error = None;
        self.shadow = None; // full redraw after (re)connect
        self.brightness = None;
    }

    /// The last step stopped sending an outdated frame; call [`Daemon::step`] again at once.
    pub fn behind(&self) -> bool {
        self.behind
    }

    /// Send what differs between the panel and `img`, one short batch at a time.
    ///
    /// Between batches a new hook event abandons the frame: the panel then holds part of it,
    /// which the shadow records exactly, so the next step diffs against what is really shown.
    /// A full redraw (no shadow) and the frame after [`MAX_PREEMPTIONS`] abandoned ones always
    /// go out completely.
    fn push(&mut self, img: Canvas, brightness: u8, now: f64) {
        let started = Instant::now();
        let rects = dirty_rects(self.shadow.as_ref(), &img, TILE);
        let batches = bands(&rects, BAND_BYTES);
        let may_preempt = self.shadow.is_some() && self.preempt_streak < MAX_PREEMPTIONS;
        let mut shadow = self.shadow.take().unwrap_or_else(|| img.clone());
        let mut sent = 0;
        let res = (|| {
            if self.brightness != Some(brightness) {
                self.display.set_brightness(brightness)?;
                self.brightness = Some(brightness);
            }
            for (i, batch) in batches.iter().enumerate() {
                if i > 0 && (self.sleep_requested() || may_preempt && self.tail.has_new()) {
                    return Ok(false);
                }
                self.display.show_many(&img, batch)?;
                for r in batch {
                    shadow.copy_rect(&img, *r);
                }
                sent += area(batch) * 2;
            }
            Ok::<bool, DeviceError>(true)
        })();
        if !batches.is_empty() {
            log::debug!(
                "push: {} rects, {sent} bytes, {} ms, preempted={}",
                rects.len(),
                started.elapsed().as_millis(),
                matches!(res, Ok(false)),
            );
        }
        match res {
            Ok(done) => {
                self.shadow = Some(shadow);
                self.behind = !done;
                self.preempt_streak = if done { 0 } else { self.preempt_streak + 1 };
            }
            Err(e) => {
                log::warn!("screen lost: {e}; retrying every {RECONNECT_EVERY:.0}s");
                self.display.close();
                self.behind = false;
                self.preempt_streak = 0;
                self.next_connect = now + RECONNECT_EVERY;
            }
        }
    }

    /// Turn the screen off and release it.
    pub fn shutdown(&mut self) {
        if self.display.connected() {
            let _ = self.display.screen_off();
        }
        self.display.close();
    }
}

/// The daemon as `turzx-claude run` builds it, on any display.
pub fn build<D: Display>(cfg: &Config, display: D) -> Daemon<D> {
    rotate_if_large(&cfg.events_file, MAX_LOG_BYTES);
    let mut tracker = Tracker::new(
        cfg.sessions_dir(),
        cfg.projects_dir(),
        Box::new(read_registry),
    )
    .with_limits(&cfg.limits_file)
    .with_models(cfg.models_dir());
    tracker.idle_threshold = cfg.session_idle_threshold;
    tracker.recent_max = cfg.recent_max;
    tracker.sweep_models(wall_clock());
    // replay from the start: restores attention state after a restart
    let tail = EventTail::new(&cfg.events_file, true);
    Daemon::new(
        cfg.clone(),
        display,
        tracker,
        tail,
        Some(create_input_activity()),
        Some(create_power_state()),
    )
}

/// The configured hardware screen.
pub fn hardware(cfg: &Config) -> RevA {
    let o = if cfg.flip {
        Orientation::ReverseLandscape
    } else {
        Orientation::Landscape
    };
    let mut screen = RevA::new(Selector::parse(&cfg.port), o);
    screen.set_tone(Tone::saturation(cfg.panel_saturation));
    screen
}

/// Run until SIGTERM or SIGINT, then turn the screen off.
pub fn run<D: Display>(mut daemon: Daemon<D>) -> std::io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, stop.clone())?;
    }
    log::info!(
        "turzx-claude running (events: {})",
        daemon.cfg.events_file.display()
    );
    while !stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        daemon.step(wall_clock());
        if daemon.behind() {
            continue; // newer events abandoned a frame: render the latest state now
        }
        let left = Duration::from_secs_f64(TICK).saturating_sub(started.elapsed());
        // sleep in short slices so signals and hook events are handled promptly
        let until = Instant::now() + left;
        while !stop.load(Ordering::Relaxed)
            && Instant::now() < until
            && !daemon.tail.has_new()
            && daemon.sleep_requested() == daemon.asleep
        {
            std::thread::sleep(POLL.min(until - Instant::now()));
        }
    }
    log::info!("signal received: shutting down");
    daemon.shutdown();
    log::info!("screen off, bye");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::registry::RegistryEntry;
    use crate::input::tests::TestClock;
    use chrono::{Local, NaiveDate, TimeZone};
    use serde_json::json;
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;
    use turzx::{Rect, Sim};

    fn t0() -> f64 {
        let dt = NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(17, 0, 0)
            .unwrap();
        Local.from_local_datetime(&dt).unwrap().timestamp() as f64
    }

    fn reg(sid: &str, status: &str, ts: f64, started: f64) -> RegistryEntry {
        RegistryEntry {
            pid: 1,
            session_id: sid.into(),
            cwd: "/home/u/projects/turzx".into(),
            name: None,
            name_source: None,
            status: Some(status.into()),
            started_at: started,
            updated_at: ts,
            status_updated_at: ts,
            proc_start: None,
            kind: None,
        }
    }

    struct Env<D: Display = Sim> {
        cfg: Config,
        registry: Rc<RefCell<Vec<RegistryEntry>>>,
        clock: TestClock,
        daemon: Daemon<D>,
        _dir: tempfile::TempDir,
    }

    impl Env {
        fn new(input: Option<InputActivity>, clock: TestClock) -> Env {
            Env::with_display(input, clock, Sim::new(480, 320))
        }
    }

    impl<D: Display> Env<D> {
        fn with_display(input: Option<InputActivity>, clock: TestClock, display: D) -> Env<D> {
            let dir = tempfile::tempdir().unwrap();
            let cfg = Config {
                claude_dir: dir.path().join("claude"),
                events_file: dir.path().join("events.jsonl"),
                limits_file: dir.path().join("limits.json"),
                ..Config::default()
            };
            std::fs::create_dir_all(cfg.projects_dir()).unwrap();
            let registry = Rc::new(RefCell::new(vec![reg(
                "s1",
                "busy",
                t0() - 10.0,
                t0() - 600.0,
            )]));
            let r = registry.clone();
            let tracker = Tracker::new(
                cfg.sessions_dir(),
                cfg.projects_dir(),
                Box::new(move |_| r.borrow().clone()),
            );
            let tail = EventTail::new(&cfg.events_file, false);
            let daemon = Daemon::new(cfg.clone(), display, tracker, tail, input, None);
            Env {
                cfg,
                registry,
                clock,
                daemon,
                _dir: dir,
            }
        }

        fn hook(&self, event: &str, tool: Option<&str>) {
            let mut v = json!({"ts": self.clock.get(), "session_id": "s1", "event": event});
            if let Some(t) = tool {
                v["tool"] = json!(t);
            }
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.cfg.events_file)
                .unwrap();
            writeln!(f, "{v}").unwrap();
        }

        fn run_for(&mut self, seconds: f64) -> Vec<Frame> {
            let end = self.clock.get() + seconds;
            let mut frames = Vec::new();
            while self.clock.get() < end {
                frames.push(self.daemon.step(self.clock.get()));
                self.clock.set(self.clock.get() + TICK);
            }
            frames
        }
    }

    fn away(clock: &TestClock) -> InputActivity {
        let a = InputActivity::new(clock.clock());
        a.set_available(true);
        a.on_idled(crate::input::ACTIVE_WINDOW);
        a
    }

    #[test]
    fn blink_starts_at_once_and_stops_on_typing_or_answer() {
        let clock = TestClock::at(t0());
        let activity = away(&clock);
        let mut env = Env::new(Some(activity.clone()), clock);
        let cfg = env.cfg.clone();
        env.run_for(1.0);
        assert_eq!(env.daemon.display.brightness, Some(cfg.brightness));

        env.hook("PermissionRequest", Some("Bash"));
        env.run_for(2.0);
        let log = &env.daemon.display.brightness_log;
        let recent: Vec<u8> = log[log.len().saturating_sub(8)..].to_vec();
        assert!(recent.contains(&cfg.blink_high) && recent.contains(&cfg.blink_low));

        activity.on_resumed(); // user starts typing
        let frames = env.run_for(1.0);
        let last = frames.last().unwrap();
        assert!(last.brightness == cfg.brightness && !last.outer);

        env.hook("PreToolUse", Some("Bash")); // approved
        let frames = env.run_for(2.0);
        assert_eq!(frames.last().unwrap().brightness, cfg.brightness);
        assert_eq!(env.daemon.display.brightness, Some(cfg.brightness));
    }

    #[test]
    fn reconnect_after_unplug_redraws_fully() {
        let mut env = Env::new(None, TestClock::at(t0()));
        env.run_for(1.0);
        assert!(env.daemon.display.connected());

        env.daemon.display.available = false;
        env.run_for(30.0);
        assert!(!env.daemon.display.connected());

        env.daemon.display.available = true;
        env.daemon.display.sent.clear();
        env.run_for(RECONNECT_EVERY + 1.0);
        assert!(env.daemon.display.connected());
        // full redraw, in full-width bands from the top
        assert_eq!(env.daemon.display.sent[..40], full_redraw()[..]);
    }

    /// A [`Sim`] that appends a hook event to the log after chosen upload batches.
    struct Hooky {
        sim: Sim,
        log: std::path::PathBuf,
        /// `(event, after this many batches; 0 = after every batch)`
        trigger: Option<(&'static str, usize)>,
        /// The computer starts to sleep after this many batches.
        sleep_after: Option<(PowerState, usize)>,
        batches: usize,
    }

    impl Display for Hooky {
        fn size(&self) -> (u32, u32) {
            self.sim.size()
        }
        fn connected(&self) -> bool {
            self.sim.connected()
        }
        fn open(&mut self) -> Result<(), DeviceError> {
            self.sim.open()
        }
        fn close(&mut self) {
            self.sim.close();
        }
        fn set_brightness(&mut self, level: u8) -> Result<(), DeviceError> {
            self.sim.set_brightness(level)
        }
        fn show(&mut self, frame: &Canvas, rect: Rect) -> Result<(), DeviceError> {
            self.sim.show(frame, rect)
        }
        fn show_many(&mut self, frame: &Canvas, rects: &[Rect]) -> Result<(), DeviceError> {
            self.sim.show_many(frame, rects)?;
            self.batches += 1;
            if let Some((event, n)) = self.trigger
                && (n == 0 || n == self.batches)
            {
                let v =
                    json!({"ts": t0() + 1.0, "session_id": "s1", "event": event, "tool": "Bash"});
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&self.log)
                    .unwrap();
                writeln!(f, "{v}").unwrap();
            }
            if let Some((power, n)) = &self.sleep_after
                && *n == self.batches
            {
                power.enter_sleep();
            }
            Ok(())
        }
        fn screen_off(&mut self) -> Result<(), DeviceError> {
            self.sim.screen_off()
        }
    }

    /// One drawn session, then two more appear: a large update of many batches.
    fn hooky_env() -> Env<Hooky> {
        let clock = TestClock::at(t0());
        let display = Hooky {
            sim: Sim::new(480, 320),
            log: std::path::PathBuf::new(),
            trigger: None,
            sleep_after: None,
            batches: 0,
        };
        let mut env = Env::with_display(None, clock, display);
        env.daemon.display.log = env.cfg.events_file.clone();
        env.daemon.step(t0());
        let now = t0() + 1.0;
        env.registry.borrow_mut().extend([
            reg("s2", "busy", now, now - 60.0),
            reg("s3", "busy", now, now - 30.0),
        ]);
        env.daemon.display.batches = 0;
        env
    }

    #[test]
    fn newer_event_preempts_push_and_panel_ends_exact() {
        let mut env = hooky_env();
        env.daemon.display.trigger = Some(("PermissionRequest", 2));
        let now = t0() + 1.0;
        env.daemon.step(now);
        assert!(env.daemon.behind(), "large push should have been abandoned");
        assert_eq!(env.daemon.display.batches, 2);

        env.daemon.step(now);
        assert!(!env.daemon.behind());
        let snap = env.daemon.snap.as_ref().unwrap();
        assert_eq!(
            snap.live[0].state,
            crate::model::SessionState::NeedsPermission
        );
        let shown = &env.daemon.display.sim.frame;
        assert!(Some(shown) == env.daemon.shadow.as_ref());
        // the panel equals a fresh render of the newest state
        let want = env.daemon.renderer.dashboard(snap, false, false);
        let want_on = env.daemon.renderer.dashboard(snap, true, true);
        assert!(*shown == want || *shown == want_on);
    }

    #[test]
    fn preemption_is_capped() {
        let mut env = hooky_env();
        env.daemon.display.trigger = Some(("PreToolUse", 0)); // an event after every batch
        let now = t0() + 1.0;
        for _ in 0..MAX_PREEMPTIONS {
            env.daemon.step(now);
            assert!(env.daemon.behind());
        }
        env.daemon.step(now);
        assert!(!env.daemon.behind(), "frame after the cap must complete");
        assert!(Some(&env.daemon.display.sim.frame) == env.daemon.shadow.as_ref());
    }

    fn full_redraw() -> Vec<Rect> {
        (0..40)
            .map(|i| Rect::new(0, i * 8, 480, i * 8 + 8))
            .collect()
    }

    #[test]
    fn sleep_turns_screen_off_and_resume_redraws_fully() {
        let mut env = Env::new(None, TestClock::at(t0()));
        let cfg = env.cfg.clone();
        let power = PowerState::new();
        env.daemon.power = Some(power.clone());
        env.run_for(1.0);
        assert!(env.daemon.display.is_on);

        power.enter_sleep();
        env.run_for(TICK);
        assert!(!env.daemon.display.is_on && !env.daemon.display.connected());
        assert!(
            power.wait_off(Duration::ZERO),
            "daemon must confirm the screen is off"
        );

        env.daemon.display.sent.clear();
        env.run_for(RECONNECT_EVERY * 10.0);
        assert!(env.daemon.display.sent.is_empty() && !env.daemon.display.connected());

        power.resume();
        env.run_for(TICK);
        let d = &env.daemon.display;
        assert!(d.connected() && d.is_on);
        assert_eq!(d.sent[..40], full_redraw()[..]);
        assert_eq!(d.brightness, Some(cfg.brightness));
    }

    #[test]
    fn clock_jump_redraws_fully() {
        let mut env = Env::new(None, TestClock::at(t0()));
        env.run_for(1.0);
        env.daemon.display.sent.clear();
        env.clock.set(env.clock.get() + 2.0 * RESUME_GAP);
        env.run_for(TICK);
        assert!(env.daemon.display.connected());
        assert_eq!(env.daemon.display.sent[..40], full_redraw()[..]);
    }

    #[test]
    fn sleep_cuts_an_upload_short() {
        let mut env = hooky_env();
        let power = PowerState::new();
        env.daemon.power = Some(power.clone());
        env.daemon.display.sleep_after = Some((power.clone(), 2));
        let now = t0() + 1.0;
        env.daemon.step(now);
        assert!(env.daemon.behind());
        assert_eq!(env.daemon.display.batches, 2);
        env.daemon.step(now);
        assert_eq!(env.daemon.display.batches, 2);
        assert!(!env.daemon.display.sim.is_on);
        assert!(power.wait_off(Duration::ZERO));
    }

    #[test]
    fn idle_and_wake_on_new_session() {
        let mut env = Env::new(None, TestClock::at(t0()));
        let cfg = env.cfg.clone();
        env.run_for(1.0);
        env.registry.borrow_mut().clear();
        env.run_for(2.0);
        env.clock.set(env.clock.get() + cfg.idle_timeout + 1.0);
        assert_eq!(env.run_for(1.0).last().unwrap().mode, Mode::Idle);
        assert_eq!(env.daemon.display.brightness, Some(cfg.brightness_dim));

        let now = env.clock.get();
        env.registry.borrow_mut().push(reg("s2", "busy", now, now));
        let frames = env.run_for(3.0);
        assert_eq!(frames.last().unwrap().mode, Mode::Dashboard);
        assert_eq!(env.daemon.display.brightness, Some(cfg.brightness));
    }

    #[test]
    fn shutdown_turns_screen_off() {
        let mut env = Env::new(None, TestClock::at(t0()));
        env.run_for(1.0);
        env.daemon.shutdown();
        assert!(!env.daemon.display.is_on && !env.daemon.display.connected());
    }

    #[test]
    fn hidden_cost_never_reaches_screen() {
        let clock = TestClock::at(t0());
        let mut env = Env::new(None, clock);
        env.cfg.show_cost = false;
        let tracker = std::mem::replace(
            &mut env.daemon.tracker,
            Tracker::new("/nonexistent", "/nonexistent", Box::new(|_| vec![])),
        );
        let tail = EventTail::new(&env.cfg.events_file, false);
        let mut d = Daemon::new(
            env.cfg.clone(),
            Sim::new(480, 320),
            tracker,
            tail,
            None,
            None,
        );
        let snap = d.tracker.snapshot(t0());
        assert!(
            !d.renderer
                .today_items(&snap)
                .iter()
                .any(|s| s.contains('$'))
        );
    }
}
