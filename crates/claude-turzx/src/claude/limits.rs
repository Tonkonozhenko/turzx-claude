//! Read plan-limit usage saved by `claude-turzx statusline`.

use std::path::PathBuf;

use serde_json::Value;

use super::num;
use crate::claude::transcript::mtime;
use crate::model::{LimitWindow, PlanLimits};

fn window(raw: Option<&Value>, now: f64) -> Option<LimitWindow> {
    let raw = raw?;
    let used = num(raw, "used_percentage")?;
    let resets_at = num(raw, "resets_at");
    if resets_at.is_some_and(|r| r <= now) {
        return Some(LimitWindow {
            used: 0.0,
            resets_at: None,
        }); // rolled over since the last refresh
    }
    Some(LimitWindow { used, resets_at })
}

/// Parses `limits.json`, re-reading only when its mtime changes.
#[derive(Debug)]
pub struct LimitsReader {
    pub path: PathBuf,
    mtime: Option<f64>,
    raw: Option<Value>,
}

impl LimitsReader {
    pub fn new(path: impl Into<PathBuf>) -> LimitsReader {
        LimitsReader {
            path: path.into(),
            mtime: None,
            raw: None,
        }
    }

    pub fn read(&mut self, now: f64) -> Option<PlanLimits> {
        match mtime(&self.path) {
            Some(m) if Some(m) == self.mtime => {}
            Some(m) => {
                let parsed = std::fs::read(&self.path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                    .filter(Value::is_object);
                self.mtime = parsed.as_ref().map(|_| m);
                self.raw = parsed;
            }
            None => {
                self.mtime = None;
                self.raw = None;
            }
        }
        let raw = self.raw.as_ref()?;
        let session = window(raw.get("five_hour"), now);
        let week = window(raw.get("seven_day"), now);
        if session.is_none() && week.is_none() {
            return None;
        }
        Some(PlanLimits {
            session,
            week,
            updated_at: num(raw, "ts").unwrap_or(0.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_zeroes_window_after_reset() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("limits.json");
        std::fs::write(
            &p,
            r#"{"ts":1000,"five_hour":{"used_percentage":42.4,"resets_at":2000.0},"seven_day":{"used_percentage":18.0,"resets_at":9000.0}}"#,
        )
        .unwrap();
        let mut r = LimitsReader::new(&p);
        let lim = r.read(1500.0).unwrap();
        assert_eq!(lim.session.unwrap().used, 42.4);
        let lim = r.read(2500.0).unwrap(); // 5h window rolled over, week still running
        assert_eq!(
            (lim.session.unwrap().used, lim.week.unwrap().used),
            (0.0, 18.0)
        );
        assert!(
            LimitsReader::new(d.path().join("missing.json"))
                .read(0.0)
                .is_none()
        );
    }
}
