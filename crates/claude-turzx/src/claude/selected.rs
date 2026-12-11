//! Read the per-session selected model saved by `claude-turzx statusline` (`models/<sid>.json`).

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;

use super::{num, s};
use crate::claude::transcript::mtime;
use crate::statusline::safe_session_id;

/// A model id without a bracketed suffix such as `[1m]`, lowercased.
pub fn norm_model(id: &str) -> String {
    let base = match id.find('[') {
        Some(i) => &id[..i],
        None => id,
    };
    base.trim().to_lowercase()
}

/// The selected model and the time it was first seen, or `None`.
pub type Selection = Option<(String, f64)>;

/// Reads `models/<sid>.json`, re-reading a file only when its mtime changes.
#[derive(Debug)]
pub struct SelectedModels {
    pub dir: PathBuf,
    cache: HashMap<String, (Option<f64>, Selection)>,
}

impl SelectedModels {
    pub fn new(dir: impl Into<PathBuf>) -> SelectedModels {
        SelectedModels {
            dir: dir.into(),
            cache: HashMap::new(),
        }
    }

    fn path(&self, sid: &str) -> Option<PathBuf> {
        safe_session_id(sid).then(|| self.dir.join(format!("{sid}.json")))
    }

    pub fn get(&mut self, sid: &str) -> Selection {
        let path = self.path(sid)?;
        let m = mtime(&path);
        if let Some((cached, sel)) = self.cache.get(sid)
            && *cached == m
        {
            return sel.clone();
        }
        let sel = m.and_then(|_| {
            let raw: Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            Some((s(&raw, "model")?.to_string(), num(&raw, "since")?))
        });
        self.cache.insert(sid.to_string(), (m, sel.clone()));
        sel
    }

    /// Forget an ended session and delete its file.
    pub fn remove(&mut self, sid: &str) {
        self.cache.remove(sid);
        if let Some(p) = self.path(sid) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Delete files not modified for `max_age` seconds (sessions that ended while the daemon was
    /// not running).
    pub fn sweep(&mut self, now: f64, max_age: f64) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json")
                && mtime(&p).is_some_and(|m| now - m > max_age)
            {
                let _ = std::fs::remove_file(&p);
            }
        }
        self.cache.clear();
    }
}

/// The served model differs from the selection, counting only replies newer than the selection.
pub fn mismatch(served: Option<&(String, f64)>, selected: Option<&(String, f64)>) -> bool {
    match (served, selected) {
        (Some((model, ts)), Some((sel, since))) => {
            ts > since && norm_model(model) != norm_model(sel)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(m: &str, t: f64) -> (String, f64) {
        (m.to_string(), t)
    }

    #[test]
    fn mismatch_counts_only_newer_replies() {
        let opus = sel("claude-opus-5-5[1m]", 100.0);
        assert!(mismatch(
            Some(&sel("claude-sonnet-5-5", 150.0)),
            Some(&opus)
        ));
        assert!(!mismatch(Some(&sel("claude-opus-5-5", 150.0)), Some(&opus)));
        // the reply predates a switch to sonnet
        let sonnet = sel("claude-sonnet-5-5", 200.0);
        assert!(!mismatch(
            Some(&sel("claude-opus-5-5", 150.0)),
            Some(&sonnet)
        ));
        assert!(!mismatch(Some(&sel("claude-opus-5-5", 150.0)), None));
        assert!(!mismatch(None, Some(&opus)));
    }

    #[test]
    fn reads_and_rereads_on_change() {
        let d = tempfile::tempdir().unwrap();
        let mut m = SelectedModels::new(d.path());
        assert_eq!(m.get("s1"), None);
        std::fs::write(
            d.path().join("s1.json"),
            r#"{"model":"claude-opus-5-5","since":5.0}"#,
        )
        .unwrap();
        assert_eq!(m.get("s1"), Some(sel("claude-opus-5-5", 5.0)));
        assert_eq!(m.get("../x"), None);
        m.remove("s1");
        assert!(!d.path().join("s1.json").exists());
        assert_eq!(m.get("s1"), None);
    }
}
