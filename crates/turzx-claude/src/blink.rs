//! Decides what to show and at which brightness: dashboard or idle, and the blink phase.

use crate::config::Config;
use crate::input::InputActivity;
use crate::model::ActivitySnapshot;

pub const BURN_IN_SHIFTS: [(i32, i32); 8] = [
    (0, 0),
    (4, -3),
    (-4, 3),
    (3, 4),
    (-3, -4),
    (5, 0),
    (-5, 0),
    (0, 5),
];
pub const BURN_IN_PERIOD: f64 = 300.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dashboard,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub mode: Mode,
    /// Coloured border on attention cards.
    pub borders: bool,
    /// Outer attention frame.
    pub outer: bool,
    pub brightness: u8,
    pub shift: (i32, i32),
}

/// A pure function of (snapshot, now, last input time) plus config.
///
/// A session that needs attention makes the screen pulse at once. As soon as the user touches
/// keyboard or mouse after that, pulsing stops (the card keeps a steady highlight). If the user
/// then stays away for `blink_resume_idle` while the session still waits, pulsing resumes.
/// Pulsing stops for good after `blink_limit`. Without input detection it simply pulses.
#[derive(Debug, Clone)]
pub struct BlinkController {
    pub cfg: Config,
    pub input: Option<InputActivity>,
}

impl BlinkController {
    pub fn new(cfg: Config, input: Option<InputActivity>) -> BlinkController {
        BlinkController { cfg, input }
    }

    pub fn is_idle(&self, snap: &ActivitySnapshot, now: f64) -> bool {
        snap.live.is_empty()
            && snap
                .last_ended_at
                .is_none_or(|t| now - t > self.cfg.idle_timeout)
    }

    pub fn should_pulse(&self, snap: &ActivitySnapshot, now: f64) -> bool {
        let waiting: Vec<f64> = snap
            .attention()
            .iter()
            .map(|s| s.state_since)
            .filter(|since| now - since <= self.cfg.blink_limit)
            .collect();
        if waiting.is_empty() {
            return false;
        }
        let Some(last_input) = self.input.as_ref().and_then(|i| i.last_input(now)) else {
            return true;
        };
        if now - last_input >= self.cfg.blink_resume_idle {
            return true;
        }
        // no input since the session started waiting -> the user hasn't reacted yet
        waiting.iter().any(|since| last_input <= *since)
    }

    pub fn frame(&self, snap: &ActivitySnapshot, now: f64) -> Frame {
        let cfg = &self.cfg;
        if self.is_idle(snap, now) {
            let shift =
                BURN_IN_SHIFTS[(now / BURN_IN_PERIOD).floor() as usize % BURN_IN_SHIFTS.len()];
            return Frame {
                mode: Mode::Idle,
                borders: true,
                outer: false,
                brightness: cfg.brightness_dim,
                shift,
            };
        }
        if !self.should_pulse(snap, now) {
            return Frame {
                mode: Mode::Dashboard,
                borders: true,
                outer: false,
                brightness: cfg.brightness,
                shift: (0, 0),
            };
        }
        let on = (now * 2.0).floor() as i64 % 2 == 0; // toggles every 0.5 s -> 1 Hz blink
        Frame {
            mode: Mode::Dashboard,
            borders: on,
            outer: on,
            brightness: if on { cfg.blink_high } else { cfg.blink_low },
            shift: (0, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::tests::TestClock;
    use crate::render::demo::scenario;

    fn activity(clock: &TestClock) -> InputActivity {
        let a = InputActivity::new(clock.clock());
        a.set_available(true);
        a.on_idled(crate::input::ACTIVE_WINDOW);
        a
    }

    #[test]
    fn pulses_at_1hz_and_stops_after_limit() {
        let cfg = Config::default();
        let bc = BlinkController::new(cfg.clone(), None); // no input detection -> plain blinking
        let snap = scenario("attention");
        let t0 = snap.now.floor(); // phase-aligned
        let phases: Vec<Frame> = (0..8)
            .map(|i| bc.frame(&snap, t0 + f64::from(i) * 0.25))
            .collect();
        let pattern = [true, true, false, false, true, true, false, false];
        assert_eq!(phases.iter().map(|f| f.outer).collect::<Vec<_>>(), pattern);
        assert_eq!(
            phases.iter().map(|f| f.borders).collect::<Vec<_>>(),
            pattern
        );
        let levels: std::collections::BTreeSet<u8> = phases.iter().map(|f| f.brightness).collect();
        assert_eq!(levels, [cfg.blink_low, cfg.blink_high].into());

        let late = snap
            .attention()
            .iter()
            .map(|s| s.state_since)
            .fold(f64::MIN, f64::max)
            + cfg.blink_limit
            + 1.0;
        let f = bc.frame(&snap, late);
        assert!(f.borders && !f.outer && f.brightness == cfg.brightness); // steady highlight
    }

    #[test]
    fn input_stops_blinking_and_idle_resumes_it() {
        let cfg = Config::default();
        let snap = scenario("attention");
        let clock = TestClock::at(snap.now - 300.0);
        let a = activity(&clock); // user away since before the sessions started waiting
        let bc = BlinkController::new(cfg.clone(), Some(a.clone()));
        assert!(bc.should_pulse(&snap, snap.now));

        clock.set(snap.now);
        a.on_resumed(); // user starts typing
        assert!(!bc.should_pulse(&snap, snap.now));
        let f = bc.frame(&snap, snap.now);
        assert!(f.borders && !f.outer && f.brightness == cfg.brightness);

        clock.set(snap.now + 5.0);
        a.on_idled(crate::input::ACTIVE_WINDOW); // stops typing, still not answered
        assert!(!bc.should_pulse(&snap, snap.now + 30.0));
        assert!(bc.should_pulse(&snap, snap.now + 5.0 - 2.0 + cfg.blink_resume_idle));
    }

    #[test]
    fn typing_when_attention_starts_never_blinks() {
        let snap = scenario("attention");
        let clock = TestClock::at(snap.now);
        let a = InputActivity::new(clock.clock());
        a.set_available(true);
        a.on_resumed(); // typing right now
        assert!(!BlinkController::new(Config::default(), Some(a)).should_pulse(&snap, snap.now));
    }

    #[test]
    fn idle_mode_after_timeout_and_wake() {
        let cfg = Config::default();
        let bc = BlinkController::new(cfg.clone(), None);
        let empty = scenario("empty");
        assert_eq!(bc.frame(&empty, empty.now).mode, Mode::Dashboard); // ended 3 min ago
        let idle = bc.frame(
            &empty,
            empty.last_ended_at.unwrap() + cfg.idle_timeout + 1.0,
        );
        assert_eq!(
            (idle.mode, idle.brightness),
            (Mode::Idle, cfg.brightness_dim)
        );
        assert_eq!(
            bc.frame(&scenario("dashboard"), empty.now + 10_000.0).mode,
            Mode::Dashboard
        );
    }
}
