//! System sleep: turn the screen off before the computer suspends, redraw after it wakes.
//!
//! A suspend does not stop the daemon (the systemd user service keeps running), and USB ports
//! often stay powered, so without this the panel shows its last frame all night.
//!
//! [`PowerState`] is the platform-neutral state; a backend thread feeds it with
//! [`PowerState::enter_sleep`] and [`PowerState::resume`]. The daemon loop, which owns the
//! display, polls [`PowerState::sleeping`], turns the screen off and then calls
//! [`PowerState::confirm_off`]; the backend waits for that ([`PowerState::wait_off`]) before it
//! lets the OS go on. Backends:
//!
//! - systemd-logind `PrepareForSleep` with a delay inhibitor lock: [`logind`]
//!
//! Without a backend the daemon still notices a resume by the jump of the wall clock.

#[cfg(target_os = "linux")]
pub mod logind;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const RETRY_EVERY: Duration = Duration::from_secs(30);

/// A source of sleep/resume notifications, run on its own thread.
pub trait SleepBackend: Send + 'static {
    fn name(&self) -> &'static str;
    /// Feed `power` until it fails; return an error on failure (the caller retries).
    fn run(&mut self, power: &PowerState) -> Result<(), String>;
}

#[derive(Default)]
struct Inner {
    sleeping: AtomicBool,
    resumes: AtomicU64,
    /// The daemon turned the screen off for the current sleep.
    off: Mutex<bool>,
    off_cv: Condvar,
}

/// Whether the computer is about to sleep, shared between the backend and the daemon loop.
#[derive(Clone, Default)]
pub struct PowerState {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for PowerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PowerState")
            .field("sleeping", &self.sleeping())
            .field("resumes", &self.resumes())
            .finish()
    }
}

impl PowerState {
    pub fn new() -> PowerState {
        PowerState::default()
    }

    fn off(&self) -> std::sync::MutexGuard<'_, bool> {
        self.inner.off.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Backends: the computer is about to sleep.
    pub fn enter_sleep(&self) {
        *self.off() = false;
        self.inner.sleeping.store(true, Ordering::SeqCst);
    }

    /// Backends: wait until the daemon turned the screen off, at most `timeout`.
    /// Returns whether it did.
    pub fn wait_off(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut off = self.off();
        while !*off {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            off = self
                .inner
                .off_cv
                .wait_timeout(off, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Backends: the computer woke up.
    pub fn resume(&self) {
        self.inner.sleeping.store(false, Ordering::SeqCst);
        self.inner.resumes.fetch_add(1, Ordering::SeqCst);
    }

    /// Daemon: the screen is off (or was not connected); the backend may let the OS sleep.
    pub fn confirm_off(&self) {
        *self.off() = true;
        self.inner.off_cv.notify_all();
    }

    pub fn sleeping(&self) -> bool {
        self.inner.sleeping.load(Ordering::SeqCst)
    }

    /// How many resumes were reported; a change means "redraw everything".
    pub fn resumes(&self) -> u64 {
        self.inner.resumes.load(Ordering::SeqCst)
    }

    /// Run `backend` on a background thread, restarting it after failures.
    pub fn start(&self, mut backend: Box<dyn SleepBackend>) {
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("sleep-{}", backend.name()))
            .spawn(move || {
                let mut warned = false;
                loop {
                    if let Err(e) = backend.run(&me) {
                        if warned {
                            log::debug!("sleep backend {}: {e}", backend.name());
                        } else {
                            log::warn!(
                                "sleep backend {}: {e}; the screen may stay on while the \
                                 computer sleeps (retrying every {}s)",
                                backend.name(),
                                RETRY_EVERY.as_secs()
                            );
                            warned = true;
                        }
                    }
                    // never leave the daemon dark because the backend died mid-sleep
                    if me.sleeping() {
                        me.resume();
                    }
                    std::thread::sleep(RETRY_EVERY);
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot start sleep-watch thread: {e}");
        }
    }
}

/// The backend for this system, if any.
pub fn select_backend() -> Option<Box<dyn SleepBackend>> {
    #[cfg(target_os = "linux")]
    return Some(Box::new(logind::LogindBackend::default()));
    #[cfg(not(target_os = "linux"))]
    {
        log::info!("no sleep notification on this system; the screen is redrawn after wake-up");
        None
    }
}

/// Power state fed by the platform backend (or never sleeping without one).
pub fn create_power_state() -> PowerState {
    let power = PowerState::new();
    if let Some(b) = select_backend() {
        power.start(b);
    }
    power
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_off_returns_on_confirm() {
        let p = PowerState::new();
        p.enter_sleep();
        assert!(p.sleeping());
        let daemon = p.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            daemon.confirm_off();
        });
        let started = Instant::now();
        assert!(p.wait_off(Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_secs(1));
        t.join().unwrap();
    }

    #[test]
    fn wait_off_times_out_without_confirm() {
        let p = PowerState::new();
        p.enter_sleep();
        let started = Instant::now();
        assert!(!p.wait_off(Duration::from_millis(50)));
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn confirm_from_a_previous_sleep_does_not_count() {
        let p = PowerState::new();
        p.enter_sleep();
        p.confirm_off();
        p.resume();
        assert!(!p.sleeping() && p.resumes() == 1);
        p.enter_sleep();
        assert!(!p.wait_off(Duration::from_millis(10)));
    }
}
