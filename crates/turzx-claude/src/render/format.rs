//! Text formatting helpers for the screen.

use chrono::{Local, TimeZone};

use crate::model::{Session, SessionState};

/// Compact duration: `42s`, `18m`, `1h 05m`, `2d 3h`.
pub fn fmt_duration(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s < 60 {
        return format!("{s}s");
    }
    let m = s / 60;
    if m < 60 {
        return format!("{m}m");
    }
    let (h, m) = (m / 60, m % 60);
    if h < 24 {
        return format!("{h}h {m:02}m");
    }
    format!("{}d {}h", h / 24, h % 24)
}

/// Wait time as `m:ss` for attention states, run time otherwise.
pub fn fmt_elapsed(s: &Session, now: f64) -> String {
    let secs = s.elapsed(now) as u64;
    if s.attention() {
        if secs < 3600 {
            return format!("{}:{:02}", secs / 60, secs % 60);
        }
        return fmt_duration(secs as f64);
    }
    if s.state == SessionState::Idle {
        return fmt_duration(secs as f64);
    }
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        fmt_duration(secs as f64)
    }
}

pub fn fmt_tokens(n: u64) -> String {
    let f = n as f64;
    if n >= 1_000_000 {
        format!("{:.2}M", f / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.0}k", f / 1000.0)
    } else if n >= 1000 {
        format!("{:.1}k", f / 1000.0)
    } else {
        n.to_string()
    }
}

/// Model family (`opus`, `sonnet`, ...) or the id without `claude-`, max 12 chars.
pub fn model_short(model: &str) -> String {
    let m = model.to_lowercase();
    for name in ["fable", "mythos", "opus", "sonnet", "haiku"] {
        if m.contains(name) {
            return name.to_string();
        }
    }
    m.strip_prefix("claude-")
        .unwrap_or(&m)
        .chars()
        .take(12)
        .collect()
}

/// Time until a plan-limit window resets: `42m`, `2h 10m`, or the weekday beyond a day.
pub fn fmt_reset(resets_at: Option<f64>, now: f64) -> String {
    let Some(at) = resets_at else {
        return String::new();
    };
    let left = (at - now).max(0.0) as u64;
    if left < 3600 {
        return format!("{}m", (left / 60).max(1));
    }
    if left < 24 * 3600 {
        return format!("{}h {:02}m", left / 3600, left % 3600 / 60);
    }
    Local
        .timestamp_opt(at as i64, 0)
        .single()
        .map(|d| d.format("%a %H:%M").to_string())
        .unwrap_or_default()
}

/// Local `HH:MM` of an epoch timestamp.
pub fn hhmm(ts: f64) -> String {
    Local
        .timestamp_opt(ts.floor() as i64, 0)
        .single()
        .map(|d| d.format("%H:%M").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::mk;

    #[test]
    fn durations() {
        assert_eq!(fmt_duration(42.0), "42s");
        assert_eq!(fmt_duration(18.0 * 60.0 + 5.0), "18m");
        assert_eq!(fmt_duration(3600.0 + 5.0 * 60.0), "1h 05m");
        assert_eq!(fmt_duration(2.0 * 86400.0 + 3.0 * 3600.0), "2d 3h");
        assert_eq!(fmt_duration(-5.0), "0s");
    }

    #[test]
    fn elapsed_by_state() {
        use SessionState::*;
        assert_eq!(
            fmt_elapsed(&mk("a", WaitingInput, 0.0, 815.0), 1000.0),
            "3:05"
        );
        assert_eq!(
            fmt_elapsed(&mk("a", NeedsPermission, 0.0, 0.0), 7200.0),
            "2h 00m"
        );
        assert_eq!(fmt_elapsed(&mk("a", Working, 978.0, 978.0), 1000.0), "22s");
        assert_eq!(
            fmt_elapsed(&mk("a", Working, 748.0, 748.0), 1000.0),
            "4m 12s"
        );
        assert_eq!(fmt_elapsed(&mk("a", Idle, 0.0, 0.0), 2280.0), "38m");
    }

    #[test]
    fn tokens_and_models() {
        assert_eq!(fmt_tokens(1_240_000), "1.24M");
        assert_eq!(fmt_tokens(84_000), "84k");
        assert_eq!(fmt_tokens(8_400), "8.4k");
        assert_eq!(fmt_tokens(840), "840");
        assert_eq!(model_short("claude-opus-5-5"), "opus");
        assert_eq!(model_short("claude-sonnet-5-5"), "sonnet");
        assert_eq!(model_short("claude-something-else-long"), "something-el");
    }

    #[test]
    fn reset_countdown() {
        assert_eq!(fmt_reset(None, 0.0), "");
        assert_eq!(fmt_reset(Some(30.0), 0.0), "1m");
        assert_eq!(fmt_reset(Some(42.0 * 60.0), 0.0), "42m");
        assert_eq!(fmt_reset(Some(2.0 * 3600.0 + 600.0), 0.0), "2h 10m");
        assert_eq!(fmt_reset(Some(3.0 * 86400.0), 0.0).len(), "Sat 01:00".len());
    }
}
