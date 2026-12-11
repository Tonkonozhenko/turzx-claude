//! User input activity (keyboard/mouse) for "stop blinking when I start typing".
//!
//! Claude Code has no hook for typing in the prompt box (only `UserPromptSubmit` on Enter), so
//! the daemon asks the OS when the user last touched an input device. Only timestamps are used:
//! no key data, no window information.
//!
//! [`InputActivity`] is the platform-neutral state; a backend thread feeds it, either
//! event-driven ([`InputActivity::on_idled`] / [`InputActivity::on_resumed`]) or by polling
//! ([`InputActivity::report_idle_seconds`]). Backends:
//!
//! - Wayland `ext-idle-notify-v1` (KWin, Sway, Hyprland, Mutter >= 47): [`wayland`]. Used on
//!   every Linux session; it keeps retrying until a compositor socket is reachable, so a daemon
//!   started before the desktop (or an X11 session) just blinks plainly meanwhile.
//! - macOS IOKit `HIDIdleTime` via `ioreg`: [`macos`]
//!
//! Without a backend `last_input` returns `None` and callers fall back to plain blinking.

pub mod macos;
#[cfg(target_os = "linux")]
pub mod wayland;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Input within this many seconds counts as "active now".
pub const ACTIVE_WINDOW: f64 = 2.0;
const RETRY_EVERY: Duration = Duration::from_secs(30);

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

pub fn wall_clock() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// A source of input-idle information, run on its own thread.
pub trait IdleBackend: Send + 'static {
    fn name(&self) -> &'static str;
    /// Feed `activity` until `stop` is set; return an error on failure (the caller retries).
    fn run(&mut self, activity: &InputActivity, stop: &AtomicBool) -> Result<(), String>;
}

#[derive(Debug, Default)]
struct State {
    available: bool,
    active: bool,
    last_input: Option<f64>,
}

/// Tracks when the user last touched keyboard or mouse.
///
/// `last_input(now)` is `now` while the user is active, the estimated time of the last input
/// when idle, or `None` when no backend is working.
#[derive(Clone)]
pub struct InputActivity {
    state: Arc<Mutex<State>>,
    clock: Clock,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for InputActivity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InputActivity")
            .field("state", &*self.state.lock().unwrap())
            .finish()
    }
}

impl InputActivity {
    pub fn new(clock: Clock) -> InputActivity {
        InputActivity {
            state: Arc::default(),
            clock,
            stop: Arc::default(),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Event backends: input happened just now.
    pub fn on_resumed(&self) {
        let now = (self.clock)();
        self.with(|s| {
            s.active = true;
            s.last_input = Some(now);
        });
    }

    /// Event backends: no input for `idle_for` seconds.
    pub fn on_idled(&self, idle_for: f64) {
        let now = (self.clock)();
        self.with(|s| {
            s.active = false;
            s.last_input = Some(now - idle_for);
        });
    }

    /// Polling backends: the OS reports `idle` seconds since the last input.
    pub fn report_idle_seconds(&self, idle: f64) {
        let now = (self.clock)();
        self.with(|s| {
            s.last_input = Some(now - idle.max(0.0));
            s.active = idle < ACTIVE_WINDOW;
        });
    }

    pub fn set_available(&self, available: bool) {
        self.with(|s| {
            s.available = available;
            if !available {
                s.active = false;
            }
        });
    }

    pub fn last_input(&self, now: f64) -> Option<f64> {
        self.with(|s| {
            if !s.available {
                None
            } else if s.active {
                Some(now)
            } else {
                s.last_input
            }
        })
    }

    /// Run `backend` on a background thread, restarting it after failures.
    pub fn start(&self, mut backend: Box<dyn IdleBackend>) {
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("idle-{}", backend.name()))
            .spawn(move || {
                while !me.stop.load(Ordering::Relaxed) {
                    if let Err(e) = backend.run(&me, &me.stop) {
                        log::debug!("idle backend {}: {e}", backend.name());
                    }
                    me.set_available(false);
                    std::thread::sleep(RETRY_EVERY);
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot start input-idle thread: {e}");
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The backend for this session, if any.
pub fn select_backend() -> Option<Box<dyn IdleBackend>> {
    if cfg!(target_os = "macos") {
        return Some(Box::new(macos::MacIdleBackend));
    }
    // Not gated on WAYLAND_DISPLAY: at boot the daemon can start before the compositor exports it.
    // The backend finds the socket itself and is retried until a compositor is reachable.
    #[cfg(target_os = "linux")]
    return Some(Box::new(wayland::WaylandIdleBackend));
    #[cfg(not(target_os = "linux"))]
    {
        log::info!(
            "no input-idle backend for this session; attention blinking will not stop on typing"
        );
        None
    }
}

/// Input activity fed by the platform backend (or always unavailable without one).
pub fn create_input_activity() -> InputActivity {
    let activity = InputActivity::new(Arc::new(wall_clock));
    if let Some(b) = select_backend() {
        activity.start(b);
    }
    activity
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    /// A settable clock for tests (seconds stored as f64 bits).
    #[derive(Clone, Default)]
    pub struct TestClock(Arc<AtomicU64>);

    impl TestClock {
        pub fn at(t: f64) -> TestClock {
            let c = TestClock::default();
            c.set(t);
            c
        }
        pub fn set(&self, t: f64) {
            self.0.store(t.to_bits(), Ordering::SeqCst);
        }
        pub fn get(&self) -> f64 {
            f64::from_bits(self.0.load(Ordering::SeqCst))
        }
        pub fn clock(&self) -> Clock {
            let me = self.clone();
            Arc::new(move || me.get())
        }
    }

    #[test]
    fn polling_backend_semantics() {
        let c = TestClock::at(1000.0);
        let a = InputActivity::new(c.clock());
        assert_eq!(a.last_input(1000.0), None);
        a.set_available(true);
        a.report_idle_seconds(0.3);
        assert_eq!(a.last_input(1000.0), Some(1000.0)); // active
        a.report_idle_seconds(42.0);
        assert_eq!(a.last_input(1000.0), Some(958.0));
    }
}
