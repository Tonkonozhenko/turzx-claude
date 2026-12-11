//! Readers for Claude Code's local files. The formats are internal to Claude Code (CLI 2.1.341)
//! and parsed tolerantly: anything unexpected is skipped, never fatal.

pub mod events;
pub mod limits;
pub mod pricing;
pub mod registry;
pub mod selected;
pub mod transcript;

use serde_json::Value;

/// `v[key]` as a string.
pub(crate) fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

/// `v[key]` as a number (integer or float, not bool).
pub(crate) fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key)?.as_f64()
}

/// `v[key]` as an integer (floats are rejected).
pub(crate) fn int(v: &Value, key: &str) -> Option<i64> {
    let x = v.get(key)?;
    if x.is_i64() || x.is_u64() {
        x.as_i64()
    } else {
        None
    }
}

/// Positive integer counter, 0 for anything else.
pub(crate) fn count(v: &Value, key: &str) -> u64 {
    int(v, key).filter(|n| *n > 0).map_or(0, |n| n as u64)
}

/// Last path component of a working directory (`/home/u/projects/turzx/` -> `turzx`).
pub fn project_name(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches('/');
    match trimmed.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => cwd.to_string(),
    }
}
