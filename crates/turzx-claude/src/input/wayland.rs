//! Wayland input-idle backend (`ext-idle-notify-v1`).
//!
//! Binds `wl_seat` and `ext_idle_notifier_v1` and requests an *input* idle notification:
//! "idled" after [`IDLE_TIMEOUT_MS`] without input, "resumed" on the next input.

use std::sync::atomic::{AtomicBool, Ordering};

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1, ext_idle_notifier_v1,
};

use super::{IdleBackend, InputActivity};

pub const IDLE_TIMEOUT_MS: u32 = 2000;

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
        let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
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
