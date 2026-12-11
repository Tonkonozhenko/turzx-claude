//! Live-session registry: `~/.claude/sessions/<pid>.json`.

use std::path::Path;

use serde_json::Value;

use super::{int, num, s};

#[derive(Debug, Clone, PartialEq)]
pub struct RegistryEntry {
    pub pid: i64,
    pub session_id: String,
    pub cwd: String,
    pub name: Option<String>,
    pub name_source: Option<String>,
    /// `busy` / `idle` (other values tolerated).
    pub status: Option<String>,
    /// Epoch seconds.
    pub started_at: f64,
    pub updated_at: f64,
    pub status_updated_at: f64,
    pub proc_start: Option<String>,
    pub kind: Option<String>,
}

/// Field 22 (starttime) of `/proc/<pid>/stat`, or `None` if the process is gone.
pub fn proc_start_time(pid: i64) -> Option<String> {
    let raw = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm (field 2) may contain spaces and parens: split after the last ')'
    let rest = &raw[raw.rfind(')')? + 1..];
    // the first field after ')' is field 3 (state), so field 22 is the 20th
    rest.split_whitespace().nth(19).map(str::to_string)
}

/// The process exists and, when known, was started at `proc_start` (guards against pid reuse).
pub fn is_alive(pid: i64, proc_start: Option<&str>) -> bool {
    let Ok(pid32) = i32::try_from(pid) else {
        return false;
    };
    if pid32 <= 0 {
        return false;
    }
    // SAFETY: kill with signal 0 only checks for existence and permission.
    let rc = unsafe { libc::kill(pid32, 0) };
    if rc != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
        return false;
    }
    if let Some(expected) = proc_start
        && let Some(current) = proc_start_time(pid)
        && current != expected
    {
        return false;
    }
    true
}

fn ms(v: &Value, key: &str) -> Option<f64> {
    num(v, key).map(|x| x / 1000.0)
}

pub fn parse_entry(d: &Value) -> Option<RegistryEntry> {
    if !d.is_object() {
        return None;
    }
    let pid = int(d, "pid")?;
    let session_id = s(d, "sessionId")?.to_string();
    let cwd = s(d, "cwd")?.to_string();
    let started_at = ms(d, "startedAt")?;
    let updated_at = ms(d, "updatedAt")
        .filter(|x| *x != 0.0)
        .unwrap_or(started_at);
    let status_updated_at = ms(d, "statusUpdatedAt")
        .filter(|x| *x != 0.0)
        .unwrap_or(updated_at);
    let opt = |k: &str| s(d, k).map(str::to_string);
    let proc_start = match d.get("procStart") {
        None | Some(Value::Null) => None,
        Some(Value::String(x)) => Some(x.clone()),
        Some(other) => Some(other.to_string()),
    };
    Some(RegistryEntry {
        pid,
        session_id,
        cwd,
        name: opt("name").filter(|n| !n.trim().is_empty()),
        name_source: opt("nameSource"),
        status: opt("status"),
        started_at,
        updated_at,
        status_updated_at,
        proc_start,
        kind: opt("kind"),
    })
}

/// Entries whose owning process is still running, in file-name order.
pub fn read_registry_with(
    dir: &Path,
    alive: impl Fn(i64, Option<&str>) -> bool,
) -> Vec<RegistryEntry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let parsed = std::fs::read(&f)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let Some(entry) = parsed.as_ref().and_then(parse_entry) else {
            log::debug!(
                "skip registry file {}: unreadable or unexpected shape",
                f.display()
            );
            continue;
        };
        if alive(entry.pid, entry.proc_start.as_deref()) {
            out.push(entry);
        } else {
            log::debug!(
                "stale registry entry pid={} session={}",
                entry.pid,
                entry.session_id
            );
        }
    }
    out
}

pub fn read_registry(dir: &Path) -> Vec<RegistryEntry> {
    read_registry_with(dir, is_alive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(dir: &Path, pid: i64) {
        let data = json!({
            "pid": pid,
            "sessionId": format!("s-{pid}"),
            "cwd": "/home/u/projects/turzx",
            "startedAt": 1_796_919_580_800u64,
            "updatedAt": 1_796_919_718_894u64,
            "statusUpdatedAt": 1_796_919_717_197u64,
            "status": "busy",
            "name": "Turzx stats",
            "procStart": "123",
        });
        std::fs::write(dir.join(format!("{pid}.json")), data.to_string()).unwrap();
    }

    #[test]
    fn reads_live_and_skips_stale_and_malformed() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), 1);
        write(d.path(), 2);
        std::fs::write(d.path().join("3.json"), "{not json").unwrap();
        std::fs::write(d.path().join("4.json"), json!({"pid": "x"}).to_string()).unwrap();
        let entries = read_registry_with(d.path(), |pid, _| pid == 1);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.session_id, "s-1");
        assert_eq!(e.status.as_deref(), Some("busy"));
        assert_eq!(e.name.as_deref(), Some("Turzx stats"));
        assert_eq!(e.started_at, 1_796_919_580.8);
        assert_eq!(e.status_updated_at, 1_796_919_717.197);
    }

    #[test]
    fn missing_dir_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_registry(&d.path().join("nope")).is_empty());
    }

    #[test]
    fn is_alive_checks_pid_reuse() {
        let me = i64::from(std::process::id());
        let start = proc_start_time(me).unwrap();
        assert!(is_alive(me, Some(&start)));
        assert!(!is_alive(me, Some("1")));
        assert!(!is_alive((1 << 22) + 12345, None));
    }
}
