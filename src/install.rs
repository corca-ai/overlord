//! Legacy hook cleanup and the optional Pi request-preview extension.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

fn home() -> Result<PathBuf, String> {
    std::env::var("HOME")
        .map(PathBuf::from)
        .map_err(|_| "HOME is not set".to_string())
}

fn is_ours(h: &Value) -> bool {
    h.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains("overlord hook ") || c.contains("overlord' hook "))
}

/// Removes overlord's hook commands and the groups/events they leave empty.
/// Returns whether anything of ours was there to remove.
fn strip_ours(hooks: &mut Map<String, Value>) -> bool {
    let mut removed = false;
    for groups in hooks.values_mut() {
        let Some(arr) = groups.as_array_mut() else { continue };
        for g in arr.iter_mut() {
            if let Some(inner) = g.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = inner.len();
                inner.retain(|h| !is_ours(h));
                removed |= inner.len() != before;
            }
        }
        arr.retain(|g| g.get("hooks").and_then(Value::as_array).is_none_or(|a| !a.is_empty()));
    }
    hooks.retain(|_, v| v.as_array().is_none_or(|a| !a.is_empty()));
    removed
}

/// Removes legacy overlord hooks from one agent configuration. A file without
/// them is left byte-for-byte alone: no reformatting, no backup.
fn remove_hooks(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut root: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if !root
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .is_some_and(strip_ours)
    {
        println!("{}: unchanged", path.display());
        return Ok(());
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let bak = path.with_extension(format!("json.overlord-bak-{ts}"));
    std::fs::copy(path, &bak).map_err(|e| e.to_string())?;
    println!("{}: backup {}", path.display(), bak.display());
    let new = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())? + "\n";
    // Written in place (not renamed over) so a symlinked dotfile stays a symlink.
    std::fs::write(path, new).map_err(|e| e.to_string())?;
    println!("{}: removed overlord hooks", path.display());
    Ok(())
}

/// `install-hooks`: state now comes from agent files, so the only remaining job
/// is removing the hooks that earlier versions installed.
pub fn run(args: &[String]) -> Result<(), String> {
    if !args.iter().any(|a| a == "--uninstall") {
        println!("overlord: hooks are no longer needed; state is read directly from agent files");
        return Ok(());
    }
    let which: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| matches!(*a, "claude" | "codex"))
        .collect();
    if which.is_empty() || which.contains(&"claude") {
        remove_hooks(&home()?.join(".claude/settings.json"))?;
    }
    if which.is_empty() || which.contains(&"codex") {
        remove_hooks(&home()?.join(".codex/hooks.json"))?;
    }
    Ok(())
}

fn write_pi_link(path: &Path, has_previous: bool, source: &str) -> Result<(), String> {
    if has_previous {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        std::fs::copy(path, path.with_extension(format!("ts.overlord-bak-{stamp}"))).map_err(|e| e.to_string())?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, source).map_err(|e| e.to_string())?;
    println!("pi: installed request preview bridge; applies on the next Pi start or /reload");
    Ok(())
}

/// Pi needs only a PID-specific request bridge when its JSONL file is not held open.
pub fn pi_link(uninstall: bool) -> Result<(), String> {
    let root = match std::env::var_os("PI_CODING_AGENT_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => home()?.join(".pi/agent"),
    };
    if !root.is_dir() {
        return Ok(());
    }
    let path = root.join("extensions/overlord-request-preview.ts");
    let previous = std::fs::read_to_string(&path).ok();
    if previous
        .as_ref()
        .is_some_and(|s| !s.starts_with("// Overlord Pi request bridge."))
    {
        return Err(format!("{}: preserving an existing foreign extension", path.display()));
    }
    if uninstall {
        if previous.is_some() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let source = include_str!("../assets/pi-request-preview.ts");
    if previous.as_deref() == Some(source) {
        return Ok(());
    }
    write_pi_link(&path, previous.is_some(), source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn strip_keeps_foreign_hooks() {
        let mut v = json!({
            "Stop": [
                {"hooks": [{"type": "command", "command": "other"}, {"type": "command", "command": "'/x' overlord hook claude"}]},
                {"hooks": [{"type": "command", "command": "'/x/overlord' hook claude"}]}
            ],
            "PreToolUse": [{"matcher": "*", "hooks": [{"type": "command", "command": "/bin/overlord hook codex"}]}]
        });
        assert!(strip_ours(v.as_object_mut().unwrap()));
        assert_eq!(
            v,
            json!({"Stop": [{"hooks": [{"type": "command", "command": "other"}]}]})
        );
        assert!(!strip_ours(v.as_object_mut().unwrap()), "nothing of ours is left");
    }
    #[test]
    fn removal_rewrites_only_files_that_contain_our_hooks() {
        let dir = std::env::temp_dir().join(format!("overlord-install-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let backups = || {
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains("overlord-bak"))
                .count()
        };
        // Foreign formatting and no hooks of ours: untouched, not even a backup.
        let foreign = "{\"model\":\"x\",\n\t\"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"other\"}]}]}}";
        for text in [foreign, "{\"model\":\"x\"}", "[]"] {
            std::fs::write(&path, text).unwrap();
            remove_hooks(&path).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        assert_eq!(backups(), 0);
        std::fs::write(&path, "{\"model\":\"x\",\"hooks\":{\"Stop\":[{\"hooks\":[{\"type\":\"command\",\"command\":\"'/x/overlord' hook claude\"}]}]}}").unwrap();
        remove_hooks(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&std::fs::read_to_string(&path).unwrap()).unwrap(),
            json!({"model": "x", "hooks": {}})
        );
        assert_eq!(backups(), 1);
        remove_hooks(&dir.join("missing.json")).unwrap();
        assert!(remove_hooks(&dir).is_err(), "an unreadable configuration is reported");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
