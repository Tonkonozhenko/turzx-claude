//! Merge and remove our hook entries and status line wrapper in Claude Code's `settings.json`.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

pub const HOOK_EVENTS: [&str; 7] = [
    "Notification",
    "PermissionRequest",
    "Stop",
    "UserPromptSubmit",
    "PreToolUse",
    "SessionStart",
    "SessionEnd",
];
pub const HOOK_TIMEOUT_S: u64 = 2;

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("{0}")]
    Shape(String),
    #[error("{path}: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> InstallError + '_ {
    move |source| InstallError::Io {
        path: path.to_owned(),
        source,
    }
}

fn is_ours(hook: &Value) -> bool {
    let cmd = hook.get("command").and_then(Value::as_str).unwrap_or("");
    // `turzx-claude` is the name before the rename; install replaces its entries.
    cmd.contains("claude-turzx hook") || cmd.contains("turzx-claude hook")
}

fn entry(command: &str) -> Value {
    json!({"type": "command", "command": command, "timeout": HOOK_TIMEOUT_S})
}

/// Put our hook on every event (idempotent). Returns how many entries were added or changed.
pub fn merge_hooks(
    settings: &mut Map<String, Value>,
    command: &str,
) -> Result<usize, InstallError> {
    let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks
        .as_object_mut()
        .ok_or_else(|| InstallError::Shape("settings.json 'hooks' is not an object".into()))?;
    let mut changed = 0;
    for event in HOOK_EVENTS {
        let groups = hooks.entry(event).or_insert_with(|| json!([]));
        let groups = groups.as_array_mut().ok_or_else(|| {
            InstallError::Shape(format!("settings.json hooks.{event} is not a list"))
        })?;
        let mut found = false;
        for g in groups.iter_mut() {
            let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
                continue;
            };
            for h in list.iter_mut().filter(|h| is_ours(h)) {
                found = true;
                let want = entry(command);
                if let (Some(obj), Some(want)) = (h.as_object_mut(), want.as_object())
                    && want.iter().any(|(k, v)| obj.get(k) != Some(v))
                {
                    // refresh path and timeout (e.g. the binary moved)
                    obj.extend(want.clone());
                    changed += 1;
                }
            }
        }
        if !found {
            groups.push(json!({"hooks": [entry(command)]}));
            changed += 1;
        }
    }
    Ok(changed)
}

/// Remove our hook entries, and groups and events left empty. Returns how many were removed.
pub fn remove_hooks(settings: &mut Map<String, Value>) -> usize {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return 0;
    };
    let mut removed = 0;
    hooks.retain(|_, groups| {
        let Some(list) = groups.as_array_mut() else {
            return true;
        };
        list.retain_mut(|g| {
            let Some(hs) = g.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = hs.len();
            hs.retain(|h| !is_ours(h));
            removed += before - hs.len();
            !hs.is_empty()
        });
        !list.is_empty()
    });
    if hooks.is_empty() {
        settings.remove("hooks");
    }
    removed
}

/// The command a status line wraps, if it is one of our wrappers: `Some(None)` for a bare
/// wrapper, `Some(Some(cmd))` for `... --wrap cmd`, `None` when it is not ours.
fn wrapped(command: &str) -> Option<Option<String>> {
    let parts = shlex::split(command)?;
    let exe = Path::new(parts.first()?).file_name()?.to_str()?;
    let rest = match exe {
        "claude-turzx" | "turzx-claude"
            if parts.get(1).map(String::as_str) == Some("statusline") =>
        {
            &parts[2..]
        }
        _ => return None,
    };
    Some(match rest {
        [flag, cmd, ..] if flag == "--wrap" => Some(cmd.clone()),
        _ => None,
    })
}

fn quote(s: &str) -> String {
    shlex::try_quote(s).map_or_else(|_| s.to_owned(), |q| q.into_owned())
}

/// Route the status line through `wrapper` (`<exe> statusline`), keeping the user's command.
pub fn wrap_statusline(settings: &mut Map<String, Value>, wrapper: &str) -> bool {
    let current = settings.get("statusLine").cloned();
    let command = |inner: Option<String>| match inner {
        Some(cmd) => format!("{wrapper} --wrap {}", quote(&cmd)),
        None => wrapper.to_owned(),
    };
    match current {
        None => {
            settings.insert(
                "statusLine".into(),
                json!({"type": "command", "command": wrapper}),
            );
            true
        }
        Some(Value::Object(mut obj)) => {
            let Some(cmd) = obj
                .get("command")
                .and_then(Value::as_str)
                .filter(|c| !c.trim().is_empty())
            else {
                return false;
            };
            let new = match wrapped(cmd) {
                Some(inner) => command(inner), // already ours (maybe another path): re-wrap
                None if obj.get("type").and_then(Value::as_str) == Some("command") => {
                    command(Some(cmd.to_owned()))
                }
                None => return false, // unknown shape: leave it alone
            };
            if new == cmd {
                return false;
            }
            obj.insert("command".into(), new.into());
            settings.insert("statusLine".into(), Value::Object(obj));
            true
        }
        Some(_) => false,
    }
}

/// Restore the user's original status line command.
pub fn unwrap_statusline(settings: &mut Map<String, Value>) -> bool {
    let Some(Value::Object(obj)) = settings.get_mut("statusLine") else {
        return false;
    };
    let Some(inner) = obj.get("command").and_then(Value::as_str).and_then(wrapped) else {
        return false;
    };
    match inner {
        Some(cmd) => {
            obj.insert("command".into(), cmd.into());
        }
        None => {
            settings.remove("statusLine");
        }
    }
    true
}

fn load(path: &Path) -> Result<Map<String, Value>, InstallError> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let text = std::fs::read_to_string(path).map_err(io(path))?;
    match serde_json::from_str(&text).map_err(|source| InstallError::Json {
        path: path.to_owned(),
        source,
    })? {
        Value::Object(m) => Ok(m),
        _ => Err(InstallError::Shape(format!(
            "{} is not a JSON object",
            path.display()
        ))),
    }
}

/// Back up the old file (if any) and replace it atomically, keeping its permissions.
fn write(path: &Path, data: &Map<String, Value>) -> Result<Option<PathBuf>, InstallError> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut backup = None;
    if path.exists() {
        let b = path.with_file_name(format!(
            "{name}.claude-turzx-bak-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        std::fs::copy(path, &b).map_err(io(&b))?;
        backup = Some(b);
    }
    let tmp = path.with_file_name(format!(".{name}.claude-turzx-tmp"));
    let mut text = serde_json::to_string_pretty(data).map_err(|source| InstallError::Json {
        path: tmp.clone(),
        source,
    })?;
    text.push('\n');
    std::fs::write(&tmp, text).map_err(io(&tmp))?;
    if let Ok(meta) = std::fs::metadata(path) {
        std::fs::set_permissions(&tmp, meta.permissions()).map_err(io(&tmp))?;
    }
    std::fs::rename(&tmp, path).map_err(io(path))?;
    Ok(backup)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Hook entries added, updated or removed.
    pub hooks: usize,
    /// The status line was wrapped or unwrapped.
    pub statusline: bool,
    pub backup: Option<PathBuf>,
}

/// Install `hook_command` on every event and, unless `statusline` is `None`, wrap the status line.
pub fn install(
    settings: &Path,
    hook_command: &str,
    statusline: Option<&str>,
) -> Result<Outcome, InstallError> {
    let mut data = load(settings)?;
    let hooks = merge_hooks(&mut data, hook_command)?;
    let wrapped = statusline.is_some_and(|w| wrap_statusline(&mut data, w));
    let backup = if hooks > 0 || wrapped {
        write(settings, &data)?
    } else {
        None
    };
    Ok(Outcome {
        hooks,
        statusline: wrapped,
        backup,
    })
}

pub fn uninstall(settings: &Path) -> Result<Outcome, InstallError> {
    let mut data = load(settings)?;
    let hooks = remove_hooks(&mut data);
    let unwrapped = unwrap_statusline(&mut data);
    let backup = if hooks > 0 || unwrapped {
        write(settings, &data)?
    } else {
        None
    };
    Ok(Outcome {
        hooks,
        statusline: unwrapped,
        backup,
    })
}

/// `<this executable> <sub>`, shell-quoted, for settings.json.
pub fn self_command(sub: &str) -> String {
    let exe = std::env::current_exe().map_or_else(
        |_| "claude-turzx".into(),
        |p| p.to_string_lossy().into_owned(),
    );
    format!("{} {sub}", quote(&exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "/home/u/.cargo/bin/claude-turzx hook";
    const WRAP: &str = "/home/u/.cargo/bin/claude-turzx statusline";

    fn read(p: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn install_is_idempotent_and_keeps_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let original = json!({
            "statusLine": {"type": "command", "command": "ccstatusline"},
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": "notify-send done"}]}]},
        });
        std::fs::write(&p, original.to_string()).unwrap();

        let out = install(&p, CMD, None).unwrap();
        assert_eq!(out.hooks, HOOK_EVENTS.len());
        assert_eq!(read(out.backup.as_ref().unwrap()), original);

        let data = read(&p);
        assert_eq!(data["statusLine"], original["statusLine"]);
        let stop: Vec<&str> = data["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["hooks"].as_array().unwrap())
            .map(|h| h["command"].as_str().unwrap())
            .collect();
        assert_eq!(stop, ["notify-send done", CMD]);
        for event in HOOK_EVENTS {
            let ours = data["hooks"][event]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|g| g["hooks"].as_array().unwrap());
            assert_eq!(
                ours.filter(|h| h["command"] == CMD && h["timeout"] == 2)
                    .count(),
                1
            );
        }

        assert_eq!(
            install(&p, CMD, None).unwrap(),
            Outcome {
                hooks: 0,
                statusline: false,
                backup: None
            }
        );
        assert_eq!(read(&p), data);
    }

    #[test]
    fn uninstall_restores_previous_shape() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let original = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "notify-send done"}]}]}, "x": 1});
        std::fs::write(&p, original.to_string()).unwrap();
        install(&p, CMD, Some(WRAP)).unwrap();
        let out = uninstall(&p).unwrap();
        assert_eq!((out.hooks, out.statusline), (HOOK_EVENTS.len(), true));
        assert_eq!(read(&p), original);
    }

    #[test]
    fn install_creates_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let out = install(&p, CMD, None).unwrap();
        assert_eq!((out.hooks, out.backup), (HOOK_EVENTS.len(), None));
        assert_eq!(uninstall(&p).unwrap().hooks, HOOK_EVENTS.len());
        assert_eq!(read(&p), json!({}));
    }

    #[test]
    fn reinstall_from_moved_binary_updates_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let original = json!({
            "model": "opus",
            "statusLine": {"type": "command", "command": "ccstatusline", "padding": 0},
        });
        std::fs::write(&p, serde_json::to_string_pretty(&original).unwrap()).unwrap();
        install(
            &p,
            "/old/bin/turzx-claude hook",
            Some("/old/bin/turzx-claude statusline"),
        )
        .unwrap();

        let out = install(&p, CMD, Some(WRAP)).unwrap();
        assert_eq!((out.hooks, out.statusline), (HOOK_EVENTS.len(), true));
        let data = read(&p);
        let keys: Vec<&String> = data.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["model", "statusLine", "hooks"]); // key order kept
        assert_eq!(
            data["statusLine"],
            json!({"type": "command", "command": format!("{WRAP} --wrap ccstatusline"), "padding": 0})
        );
        for event in HOOK_EVENTS {
            assert_eq!(
                data["hooks"][event],
                json!([{"hooks": [{"type": "command", "command": CMD, "timeout": 2}]}])
            );
        }
        assert_eq!(install(&p, CMD, Some(WRAP)).unwrap().backup, None); // idempotent

        uninstall(&p).unwrap();
        assert_eq!(read(&p), original);
    }

    #[test]
    fn wraps_commands_that_need_quoting() {
        let mut s = Map::new();
        s.insert(
            "statusLine".into(),
            json!({"type": "command", "command": "npx ccstatusline@latest --x 'a b'"}),
        );
        assert!(wrap_statusline(&mut s, WRAP));
        assert!(!wrap_statusline(&mut s, WRAP));
        assert!(unwrap_statusline(&mut s));
        assert_eq!(
            s["statusLine"]["command"],
            "npx ccstatusline@latest --x 'a b'"
        );
    }
}
