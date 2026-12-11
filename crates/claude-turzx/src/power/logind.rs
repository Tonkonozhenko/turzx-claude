//! systemd-logind sleep backend (system D-Bus).
//!
//! Holds a *delay* inhibitor lock (`Inhibit("sleep", …, "delay")`): on `PrepareForSleep(true)`
//! logind waits until the lock is released (or `InhibitDelayMaxSec`, 5 s by default), which
//! gives the daemon time to turn the screen off. The lock is released once the daemon confirms,
//! and taken again on `PrepareForSleep(false)` for the next sleep. Delay locks are granted to
//! ordinary users by the default polkit policy; without one the signal is still handled, on a
//! best-effort basis.

use std::time::Duration;

use zbus::export::futures_core::Stream;

use super::{PowerState, SleepBackend};

/// The longest the daemon may take to turn the screen off; well under logind's 5 s.
pub const OFF_TIMEOUT: Duration = Duration::from_secs(2);

#[zbus::proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Manager {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<zbus::OwnedFd>;

    #[zbus(signal)]
    fn prepare_for_sleep(&self, start: bool) -> zbus::Result<()>;
}

#[derive(Default)]
pub struct LogindBackend {
    lock_warned: bool,
}

impl LogindBackend {
    async fn take_lock(&mut self, mgr: &ManagerProxy<'_>) -> Option<zbus::OwnedFd> {
        match mgr
            .inhibit("sleep", "claude-turzx", "turn the USB screen off", "delay")
            .await
        {
            Ok(fd) => Some(fd),
            Err(e) => {
                if !self.lock_warned {
                    log::warn!(
                        "no sleep delay lock from logind ({e}); the screen may stay on if the \
                         computer sleeps too fast"
                    );
                    self.lock_warned = true;
                }
                None
            }
        }
    }

    async fn watch(&mut self, power: &PowerState) -> zbus::Result<()> {
        let conn = zbus::Connection::system().await?;
        let mgr = ManagerProxy::new(&conn).await?;
        // subscribe before taking the lock, so no sleep can slip in between
        let mut signals = mgr.receive_prepare_for_sleep().await?;
        let mut lock = self.take_lock(&mgr).await;
        log::info!("watching for system sleep (logind)");
        while let Some(signal) = next(&mut signals).await {
            if signal.args()?.start {
                log::info!("system going to sleep: turning the screen off");
                power.enter_sleep();
                // wait off the connection's thread: the future must not block it
                let held = lock.take();
                let p = power.clone();
                std::thread::spawn(move || {
                    if !p.wait_off(OFF_TIMEOUT) {
                        log::warn!("screen not off within {OFF_TIMEOUT:?}; letting sleep go on");
                    }
                    drop(held);
                });
            } else {
                log::info!("system resumed");
                power.resume();
                if lock.is_none() {
                    lock = self.take_lock(&mgr).await;
                }
            }
        }
        Err(zbus::Error::Failure("logind signal stream ended".into()))
    }
}

impl SleepBackend for LogindBackend {
    fn name(&self) -> &'static str {
        "logind"
    }

    fn run(&mut self, power: &PowerState) -> Result<(), String> {
        zbus::block_on(self.watch(power)).map_err(|e| e.to_string())
    }
}

async fn next<S: Stream + Unpin>(s: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *s).poll_next(cx)).await
}
