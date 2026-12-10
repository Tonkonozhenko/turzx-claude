//! Main loop: track activity, render, push changed pixels, survive unplugging.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use turzx::diff::{TILE, dirty_rects};
use turzx::port::Selector;
use turzx::{Canvas, DeviceError, Display, Orientation, RevA};

use crate::blink::{BlinkController, Frame, Mode};
use crate::claude::events::{EventTail, MAX_LOG_BYTES, rotate_if_large};
use crate::claude::registry::read_registry;
use crate::config::Config;
use crate::input::{InputActivity, create_input_activity, wall_clock};
use crate::model::ActivitySnapshot;
use crate::render::renderer::{RenderOptions, Renderer};
use crate::render::theme;
use crate::tracker::Tracker;

/// Render and blink cadence.
pub const TICK: f64 = 0.25;
/// Registry poll; hook events trigger an immediate refresh.
pub const SNAPSHOT_EVERY: f64 = 1.0;
pub const RECONNECT_EVERY: f64 = 3.0;

pub struct Daemon<D: Display> {
    pub cfg: Config,
    pub display: D,
    pub tracker: Tracker,
    pub tail: EventTail,
    pub renderer: Renderer,
    pub blink: BlinkController,
    prev: Option<Canvas>,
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
            prev: None,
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
        let snap = self.snap.as_ref().expect("set above");
        let frame = self.blink.frame(snap, now);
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
        self.prev = None; // full redraw after (re)connect
        self.brightness = None;
    }

    fn push(&mut self, img: Canvas, brightness: u8, now: f64) {
        let res = (|| {
            if self.brightness != Some(brightness) {
                self.display.set_brightness(brightness)?;
                self.brightness = Some(brightness);
            }
            for r in dirty_rects(self.prev.as_ref(), &img, TILE) {
                self.display.show(&img, r)?;
            }
            Ok::<(), DeviceError>(())
        })();
        match res {
            Ok(()) => self.prev = Some(img),
            Err(e) => {
                log::warn!("screen lost: {e}; retrying every {RECONNECT_EVERY:.0}s");
                self.display.close();
                self.prev = None;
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
    .with_limits(&cfg.limits_file);
    tracker.idle_threshold = cfg.session_idle_threshold;
    tracker.recent_max = cfg.recent_max;
    // replay from the start: restores attention state after a restart
    let tail = EventTail::new(&cfg.events_file, true);
    Daemon::new(
        cfg.clone(),
        display,
        tracker,
        tail,
        Some(create_input_activity()),
    )
}

/// The configured hardware screen.
pub fn hardware(cfg: &Config) -> RevA {
    let o = if cfg.flip {
        Orientation::ReverseLandscape
    } else {
        Orientation::Landscape
    };
    RevA::new(Selector::parse(&cfg.port), o)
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
        let left = Duration::from_secs_f64(TICK).saturating_sub(started.elapsed());
        // sleep in short slices so a signal is handled promptly
        let until = Instant::now() + left;
        while !stop.load(Ordering::Relaxed) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25).min(until - Instant::now()));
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

    struct Env {
        cfg: Config,
        registry: Rc<RefCell<Vec<RegistryEntry>>>,
        clock: TestClock,
        daemon: Daemon<Sim>,
        _dir: tempfile::TempDir,
    }

    impl Env {
        fn new(input: Option<InputActivity>, clock: TestClock) -> Env {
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
            let daemon = Daemon::new(cfg.clone(), Sim::new(480, 320), tracker, tail, input);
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
        assert_eq!(env.daemon.display.sent[0], Rect::new(0, 0, 480, 320)); // full redraw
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
        let mut d = Daemon::new(env.cfg.clone(), Sim::new(480, 320), tracker, tail, None);
        let snap = d.tracker.snapshot(t0());
        assert!(
            !d.renderer
                .today_items(&snap)
                .iter()
                .any(|s| s.contains('$'))
        );
    }
}
