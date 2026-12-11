//! Wayland input-idle backend (`ext-idle-notify-v1`).
//!
//! Binds `wl_seat` and `ext_idle_notifier_v1` and requests an *input* idle notification:
//! "idled" after [`IDLE_TIMEOUT_MS`] without input, "resumed" on the next input.
//!
//! The compositor socket is resolved on every connect attempt, not taken from the environment
//! once: at boot systemd starts the daemon together with the compositor, before it exports
//! `WAYLAND_DISPLAY`, so the backend also scans `$XDG_RUNTIME_DIR` (see [`socket_candidates`]).

use std::ffi::OsString;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};

use super::{IdleBackend, InputActivity};

pub const IDLE_TIMEOUT_MS: u32 = 2000;

/// "No Wayland display" was logged at info already; later attempts log at debug.
static REPORTED_MISSING: AtomicBool = AtomicBool::new(false);

/// Compositor sockets to try, in order: `display` (`WAYLAND_DISPLAY`, an absolute path or a name
/// relative to `runtime_dir`), then the `wayland-*` sockets in `runtime_dir` sorted by name.
pub fn socket_candidates(display: Option<OsString>, runtime_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(d) = display.filter(|d| !d.is_empty()) {
        let p = PathBuf::from(d);
        if p.is_absolute() {
            out.push(p);
        } else if let Some(dir) = runtime_dir {
            out.push(dir.join(p));
        }
    }
    if let Some(dir) = runtime_dir {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with("wayland-") && !name.ends_with(".lock")
            })
            .filter(|e| e.file_type().is_ok_and(|t| t.is_socket()))
            .map(|e| e.path())
            .collect();
        found.sort();
        for p in found {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// Connect to the first candidate socket that accepts.
fn connect() -> Result<Connection, String> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let candidates = socket_candidates(std::env::var_os("WAYLAND_DISPLAY"), runtime_dir.as_deref());
    for path in &candidates {
        match UnixStream::connect(path).map(Connection::from_socket) {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(e)) => log::debug!("{}: {e}", path.display()),
            Err(e) => log::debug!("{}: {e}", path.display()),
        }
    }
    Err("no Wayland display found".into())
}

struct State {
    activity: InputActivity,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notifier_v1::ExtIdleNotifierV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ext_idle_notifier_v1::ExtIdleNotifierV1,
        _: ext_idle_notifier_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_idle_notification_v1::ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ext_idle_notification_v1::ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_idle_notification_v1::Event::Idled => {
                log::debug!("input idle");
                state.activity.on_idled(f64::from(IDLE_TIMEOUT_MS) / 1000.0)
            }
            ext_idle_notification_v1::Event::Resumed => {
                log::debug!("input resumed");
                state.activity.on_resumed()
            }
            _ => {}
        }
    }
}

pub struct WaylandIdleBackend;

impl IdleBackend for WaylandIdleBackend {
    fn name(&self) -> &'static str {
        "wayland"
    }

    fn run(&mut self, activity: &InputActivity, stop: &AtomicBool) -> Result<(), String> {
        let conn = connect().inspect_err(|e| {
            if !REPORTED_MISSING.swap(true, Ordering::Relaxed) {
                log::info!("{e} yet; attention blinking will not stop on typing until one appears");
            }
        })?;
        let (globals, mut queue) =
            registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 1..=1, ())
            .map_err(|e| format!("wl_seat: {e}"))?;
        let notifier: ext_idle_notifier_v1::ExtIdleNotifierV1 = globals
            .bind(&qh, 1..=2, ())
            .map_err(|e| format!("compositor lacks ext_idle_notifier_v1: {e}"))?;
        // v2 get_input_idle_notification ignores idle inhibitors (e.g. a playing video)
        let _notification = if notifier.version() >= 2 {
            notifier.get_input_idle_notification(IDLE_TIMEOUT_MS, &seat, &qh, ())
        } else {
            notifier.get_idle_notification(IDLE_TIMEOUT_MS, &seat, &qh, ())
        };
        let mut state = State {
            activity: activity.clone(),
        };
        activity.set_available(true);
        // "idled" arrives within the timeout unless the user is active right now
        activity.on_resumed();
        log::info!("idle-notify: watching keyboard/mouse activity (blink stops on input)");
        while !stop.load(Ordering::Relaxed) {
            queue
                .blocking_dispatch(&mut state)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::wall_clock;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;
    use std::sync::Arc;
    use std::time::Duration;

    /// Serializes the tests that set process environment variables.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn connects_without_wayland_display_by_scanning_runtime_dir() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        drop(UnixListener::bind(dir.path().join("wayland-0")).unwrap()); // stale: refuses
        let live = UnixListener::bind(dir.path().join("wayland-1")).unwrap();
        // SAFETY: serialized by ENV with the other test that sets these variables.
        unsafe {
            std::env::set_var("XDG_RUNTIME_DIR", dir.path());
            std::env::remove_var("WAYLAND_DISPLAY");
        }
        assert!(connect().is_ok());
        live.set_nonblocking(true).unwrap();
        assert!(live.accept().is_ok(), "connected to the live socket");
    }

    #[test]
    fn candidates_prefer_env_then_scan_runtime_dir() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        assert!(socket_candidates(None, Some(d)).is_empty());
        assert!(socket_candidates(Some("wayland-0".into()), None).is_empty());

        let _w1 = UnixListener::bind(d.join("wayland-1")).unwrap();
        let _w0 = UnixListener::bind(d.join("wayland-0")).unwrap();
        std::fs::write(d.join("wayland-1.lock"), "").unwrap();
        std::fs::write(d.join("wayland-2"), "").unwrap(); // not a socket
        let scanned = vec![d.join("wayland-0"), d.join("wayland-1")];
        assert_eq!(socket_candidates(None, Some(d)), scanned);
        assert_eq!(socket_candidates(Some("".into()), Some(d)), scanned);
        // env first, without a duplicate from the scan
        assert_eq!(
            socket_candidates(Some("wayland-1".into()), Some(d)),
            [d.join("wayland-1"), d.join("wayland-0")]
        );
        let abs = PathBuf::from("/elsewhere/wayland-9");
        assert_eq!(socket_candidates(Some(abs.clone().into()), Some(d))[0], abs);
    }

    fn string(s: &str) -> Vec<u8> {
        let mut data = s.as_bytes().to_vec();
        data.push(0);
        let mut out = (data.len() as u32).to_le_bytes().to_vec();
        out.extend(&data);
        out.resize(out.len() + (4 - data.len() % 4) % 4, 0);
        out
    }

    fn msg(obj: u32, opcode: u16, payload: &[u8]) -> Vec<u8> {
        let mut out = obj.to_le_bytes().to_vec();
        out.extend((((8 + payload.len() as u32) << 16) | u32::from(opcode)).to_le_bytes());
        out.extend(payload);
        out
    }

    fn global(name: u32, iface: &str, version: u32) -> Vec<u8> {
        let mut p = name.to_le_bytes().to_vec();
        p.extend(string(iface));
        p.extend(version.to_le_bytes());
        msg(2, 0, &p)
    }

    /// Read whole messages until one with `opcode` on `obj` arrives; returns everything read.
    fn read_until(conn: &mut impl Read, obj: u32, opcode: u16) -> Vec<u8> {
        let mut buf = Vec::new();
        loop {
            let mut chunk = [0u8; 4096];
            let n = conn.read(&mut chunk).unwrap();
            assert!(n > 0, "client hung up");
            buf.extend(&chunk[..n]);
            let mut off = 0;
            while off + 8 <= buf.len() {
                let o = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
                let w = u32::from_le_bytes(buf[off + 4..off + 8].try_into().unwrap());
                if o == obj && (w & 0xFFFF) as u16 == opcode {
                    return buf;
                }
                off += (w >> 16) as usize;
            }
        }
    }

    #[test]
    fn client_binds_notifier_and_tracks_idle() {
        let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("wayland-test")).unwrap();
        let compositor = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            // wl_display(1).get_registry(2) + sync(3)
            read_until(&mut c, 1, 0);
            let mut out = global(10, "wl_seat", 9);
            out.extend(global(20, "ext_idle_notifier_v1", 2));
            out.extend(msg(3, 0, &0u32.to_le_bytes())); // wl_callback.done
            c.write_all(&out).unwrap();
            // ...binds, then notifier(5).get_input_idle_notification (opcode 2)
            let binds = read_until(&mut c, 5, 2);
            std::thread::sleep(Duration::from_millis(200));
            c.write_all(&msg(6, 0, &[])).unwrap(); // idled
            std::thread::sleep(Duration::from_millis(200));
            c.write_all(&msg(6, 1, &[])).unwrap(); // resumed
            std::thread::sleep(Duration::from_millis(300));
            binds
        });

        // SAFETY: tests in this module are the only readers of these variables.
        unsafe {
            std::env::set_var("XDG_RUNTIME_DIR", dir.path());
            std::env::set_var("WAYLAND_DISPLAY", "wayland-test");
            std::env::remove_var("WAYLAND_SOCKET");
        }
        let a = InputActivity::new(Arc::new(wall_clock));
        assert_eq!(a.last_input(wall_clock()), None); // unavailable before connecting
        a.start(Box::new(WaylandIdleBackend));
        std::thread::sleep(Duration::from_millis(100));
        let now = wall_clock();
        assert_eq!(a.last_input(now), Some(now)); // active until the compositor says idle

        std::thread::sleep(Duration::from_millis(250));
        let idle_at = a.last_input(wall_clock()).unwrap();
        assert!(
            wall_clock() - idle_at >= 2.0,
            "idled: last input = now - timeout"
        );

        std::thread::sleep(Duration::from_millis(200));
        let now = wall_clock();
        assert_eq!(a.last_input(now), Some(now)); // resumed
        a.stop();

        let binds = compositor.join().unwrap();
        let text = String::from_utf8_lossy(&binds);
        assert!(text.contains("ext_idle_notifier_v1") && text.contains("wl_seat"));
        // last request: notifier(5).get_input_idle_notification(new id 6, 2000 ms, seat 4)
        let mut tail = msg(5, 2, &[]);
        tail.truncate(4);
        tail.extend((20u32 << 16 | 2).to_le_bytes());
        for v in [6u32, 2000, 4] {
            tail.extend(v.to_le_bytes());
        }
        assert!(binds.ends_with(&tail), "{binds:?}");
    }
}
