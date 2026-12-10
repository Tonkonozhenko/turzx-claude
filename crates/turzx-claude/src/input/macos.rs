//! macOS input-idle backend: IOKit `HIDIdleTime` (nanoseconds since the last HID input).
//!
//! Read with `ioreg`, which ships with macOS and needs no Accessibility or Input Monitoring
//! permission. Polled every 0.5 s. Not yet verified on real hardware; the parser is unit-tested.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::{IdleBackend, InputActivity};

const POLL_EVERY: Duration = Duration::from_millis(500);

/// Seconds from `"HIDIdleTime" = <ns>` in `ioreg` output.
pub fn parse_hid_idle_seconds(out: &str) -> Option<f64> {
    let rest = &out[out.find("\"HIDIdleTime\"")? + "\"HIDIdleTime\"".len()..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u64>().ok().map(|ns| ns as f64 / 1e9)
}

pub struct MacIdleBackend;

impl IdleBackend for MacIdleBackend {
    fn name(&self) -> &'static str {
        "macos"
    }

    fn run(&mut self, activity: &InputActivity, stop: &AtomicBool) -> Result<(), String> {
        while !stop.load(Ordering::Relaxed) {
            let out = std::process::Command::new("ioreg")
                .args(["-c", "IOHIDSystem", "-d", "4", "-k", "HIDIdleTime"])
                .output()
                .map_err(|e| e.to_string())?;
            let idle = parse_hid_idle_seconds(&String::from_utf8_lossy(&out.stdout))
                .ok_or("HIDIdleTime not found in ioreg output")?;
            activity.set_available(true);
            activity.report_idle_seconds(idle);
            std::thread::sleep(POLL_EVERY);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser() {
        let out = "  |   \"HIDIdleTime\" = 4321000000\n  |   \"Other\" = 1\n";
        assert!((parse_hid_idle_seconds(out).unwrap() - 4.321).abs() < 1e-9);
        assert_eq!(parse_hid_idle_seconds("nothing"), None);
    }
}
