//! Native Claude Code status-line wrapper and installer (replaces Python scripts).
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::fs_util::write_atomic;

fn home_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn claude_config_dir(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
}

fn claude_json_path(home: &Path) -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(".claude.json"),
        None => home.join(".claude.json"),
    }
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@%+=:,./-_".contains(&b))
    {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\"'\"'");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn is_wrapper_cmd(cmd: &str, expected: &str) -> bool {
    cmd == expected || cmd.contains("quota-statusline.py") || cmd.contains("quota-statusline")
}

/// Captures Claude's official `rate_limits` payload from stdin and forwards stdin to
/// the user's original status-line command (if any).
pub fn run_statusline() {
    let mut raw = Vec::new();
    let _ = std::io::stdin().take(1024 * 1024).read_to_end(&mut raw);
    let home = home_dir();
    run_statusline_with(&home, &claude_json_path(&home), &raw);
}

/// How long a lower use or an earlier end counts as one from before. Both can really come, with
/// another plan.
const OUTDATES_FOR_MS: u64 = 60 * 60 * 1000;

/// Whether `limits` are from before `kept`. A session that has been idle draws its line with what
/// it was told last, while others have used more since.
fn is_older(limits: &Value, kept: &Value) -> bool {
    let now_ms = crate::now_ms();
    let now = now_ms as f64 / 1000.0;
    let recent = kept["told_at"]
        .as_u64()
        .is_some_and(|at| now_ms.saturating_sub(at) < OUTDATES_FOR_MS);
    let kept = &kept["rate_limits"];
    let number = |limit: &Value, name: &str| limit.get(name).and_then(Value::as_f64);
    let windows = limits.as_object().into_iter().flatten();
    windows.into_iter().any(|(name, new)| {
        let old = &kept[name];
        let (Some(resets), Some(reset)) = (number(new, "resets_at"), number(old, "resets_at")) else {
            return false;
        };
        let used = number(new, "used_percentage") < number(old, "used_percentage");
        recent && reset > now && (resets < reset - 60.0 || (resets < reset + 60.0 && used))
    })
}

/// `limits` as they are to be kept, unless what is kept of the same account is newer.
fn dated(root: &Path, account: Option<String>, limits: &Value) -> Option<Value> {
    let now = crate::now_ms();
    let kept = std::fs::read(root.join("claude-quotas.json")).ok();
    let kept = kept
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|kept| kept["account_id"] == json!(account));
    if kept.as_ref().is_some_and(|kept| is_older(limits, kept)) {
        return None;
    }
    // The same figures again may come from an idle session: they are no news, neither here nor to
    // another host that knows better.
    let known = kept.filter(|kept| kept["rate_limits"] == *limits);
    let updated_at = known.and_then(|kept| kept["updated_at"].as_u64()).unwrap_or(now);
    Some(json!({ "account_id": account, "rate_limits": limits, "updated_at": updated_at, "told_at": now }))
}

fn capture_rate_limits(root: &Path, claude_json: &Path, raw: &[u8]) {
    let Ok(payload) = serde_json::from_slice::<Value>(raw) else {
        return;
    };
    let Some(limits) = payload
        .get("rate_limits")
        .filter(|v| v.as_object().is_some_and(|m| !m.is_empty()))
    else {
        return;
    };
    let acct_id = std::fs::read(claude_json)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|c| c.get("oauthAccount")?.get("accountUuid")?.as_str().map(String::from));
    if let Some(value) = dated(root, acct_id, limits)
        && let Ok(text) = serde_json::to_vec(&value)
    {
        let _ = write_atomic(&root.join("claude-quotas.json"), &text);
    }
}

fn forward_to_original(root: &Path, raw: &[u8]) {
    if std::env::var_os("OVERLORD_STATUSLINE_ACTIVE").is_some_and(|v| v == "1") {
        return;
    }
    let command = std::fs::read(root.join("claude-statusline-original.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("command").and_then(Value::as_str).map(String::from))
        .filter(|s| !s.is_empty());
    let Some(command) = command else { return };
    if let Ok(mut child) = Command::new("/bin/sh")
        .args(["-c", &command])
        .env("OVERLORD_STATUSLINE_ACTIVE", "1")
        .stdin(Stdio::piped())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(raw);
        }
        let _ = child.wait();
    }
}

fn run_statusline_with(home: &Path, claude_json: &Path, raw: &[u8]) {
    let root = home.join(".overlord");
    capture_rate_limits(&root, claude_json, raw);
    forward_to_original(&root, raw);
}

fn save_settings(path: &Path, settings: &Value) -> Result<(), String> {
    // Replace atomically through symlinks (dotfile repositories) while keeping file permissions.
    let real = if path.is_symlink() {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let perms = std::fs::metadata(&real).ok().map(|m| m.permissions());
    let tmp_name = format!(
        "{}.overlord-{}.tmp",
        real.file_name().and_then(|n| n.to_str()).unwrap_or("settings.json"),
        std::process::id()
    );
    let tmp = real.with_file_name(tmp_name);
    let mut text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    if let Some(p) = perms {
        let _ = std::fs::set_permissions(&tmp, p);
    }
    std::fs::rename(&tmp, &real).map_err(|e| e.to_string())
}

/// Idempotently installs or uninstalls `overlord quota-statusline` in Claude's `settings.json`.
pub fn run_install(uninstall: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let home = home_dir();
    let claude_dir = claude_config_dir(&home);
    run_install_with(&home, &claude_dir, &exe, uninstall)
}

fn load_settings(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let failed = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let bytes = std::fs::read(path).map_err(|e| failed(&e))?;
    let parsed: Value = serde_json::from_slice(&bytes).map_err(|e| failed(&e))?;
    Ok(if parsed.is_object() { parsed } else { json!({}) })
}

fn uninstall_statusline(path: &Path, saved: &Path, settings: &mut Value) -> Result<(), String> {
    let previous: Value = std::fs::read(saved)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|v: &Value| v.as_object().is_some_and(|m| !m.is_empty()))
        .unwrap_or(Value::Null);
    if let Some(obj) = settings.as_object_mut() {
        if previous.is_object() {
            obj.insert("statusLine".into(), previous);
        } else {
            obj.remove("statusLine");
        }
    }
    save_settings(path, settings)
}

fn backup_settings_file(path: &Path) {
    if !path.exists() {
        return;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let _ = std::fs::copy(
        path,
        path.with_file_name(format!("settings.json.overlord-quota-bak-{nanos}")),
    );
}

struct InstallPaths<'a> {
    path: &'a Path,
    saved: &'a Path,
}

fn install_statusline(
    paths: &InstallPaths<'_>,
    original: &Value,
    command: &str,
    settings: &mut Value,
) -> Result<(), String> {
    let current_cmd = original.get("command").and_then(Value::as_str).unwrap_or("");
    if !is_wrapper_cmd(current_cmd, command) {
        let bytes = serde_json::to_vec(original).map_err(|e| e.to_string())?;
        write_atomic(paths.saved, &bytes).map_err(|e| e.to_string())?;
    }
    backup_settings_file(paths.path);
    let mut next_sl = original.as_object().cloned().unwrap_or_default();
    next_sl.insert("type".into(), json!("command"));
    next_sl.insert("command".into(), json!(command));
    if let Some(obj) = settings.as_object_mut() {
        obj.insert("statusLine".into(), Value::Object(next_sl));
    }
    save_settings(paths.path, settings)
}

fn current_statusline(settings: &Value) -> (Value, String) {
    let original = settings
        .get("statusLine")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    let cmd = original
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    (original, cmd)
}

fn run_install_with(home: &Path, claude_dir: &Path, exe: &Path, uninstall: bool) -> Result<(), String> {
    let root = home.join(".overlord");
    let _ = std::fs::remove_file(root.join("quota-statusline.py"));
    if !claude_dir.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let path = claude_dir.join("settings.json");
    let command = format!("{} quota-statusline", shell_quote(&exe.to_string_lossy()));
    let mut settings = load_settings(&path)?;
    let (original, current_cmd) = current_statusline(&settings);
    let saved = root.join("claude-statusline-original.json");
    if uninstall {
        return is_wrapper_cmd(&current_cmd, &command)
            .then(|| uninstall_statusline(&path, &saved, &mut settings))
            .transpose()
            .map(|_| ());
    }
    if current_cmd != command {
        let paths = InstallPaths {
            path: &path,
            saved: &saved,
        };
        install_statusline(&paths, &original, &command, &mut settings)?;
    }
    println!("Claude quota capture installed; original status-line output preserved");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    struct Fixture {
        base: PathBuf,
        home: PathBuf,
        claude_dir: PathBuf,
        claude_json: PathBuf,
        settings_path: PathBuf,
        fake_exe: PathBuf,
        original: Value,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir().join(format!("overlord-statusline-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let home = base.join("home");
            let claude_dir = home.join(".claude");
            std::fs::create_dir_all(&claude_dir).unwrap();
            let claude_json = home.join(".claude.json");
            std::fs::write(
                &claude_json,
                json!({"oauthAccount": {"accountUuid": "account-one"}}).to_string(),
            )
            .unwrap();
            let settings_path = claude_dir.join("settings.json");
            let original = json!({"type": "command", "command": "true", "padding": 1});
            std::fs::write(
                &settings_path,
                json!({"statusLine": original, "unrelated": true}).to_string(),
            )
            .unwrap();
            let fake_exe = base.join("overlord");
            Self {
                base,
                home,
                claude_dir,
                claude_json,
                settings_path,
                fake_exe,
                original,
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn install_and_uninstall_preserve_original_settings() {
        let f = Fixture::new("install-uninstall");
        for _ in 0..2 {
            run_install_with(&f.home, &f.claude_dir, &f.fake_exe, false).unwrap();
        }
        assert_eq!(
            read_json(&f.home.join(".overlord/claude-statusline-original.json")),
            f.original
        );
        let updated = read_json(&f.settings_path);
        assert_eq!(updated["unrelated"], json!(true));
        assert!(
            updated["statusLine"]["command"]
                .as_str()
                .unwrap()
                .contains("quota-statusline")
        );
        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, true).unwrap();
        assert_eq!(
            read_json(&f.settings_path),
            json!({"statusLine": f.original, "unrelated": true})
        );
    }

    #[test]
    fn a_session_that_was_idle_does_not_bring_back_old_figures() {
        let f = Fixture::new("capture-old");
        let reset = crate::now_ms() / 1000 + 3600;
        let kept = |used: u32, resets: u64| {
            let limits = json!({"rate_limits": {"five_hour": {"used_percentage": used, "resets_at": resets}}});
            run_statusline_with(&f.home, &f.claude_json, limits.to_string().as_bytes());
            let kept = std::fs::read(f.home.join(".overlord/claude-quotas.json")).unwrap();
            serde_json::from_slice::<Value>(&kept).unwrap()["rate_limits"]["five_hour"]["used_percentage"].clone()
        };
        assert_eq!(kept(80, reset), 80);
        assert_eq!(kept(20, reset), 80);
        assert_eq!(kept(99, reset - 18_000), 80, "of the window before");
        assert_eq!(kept(81, reset), 81);
        assert_eq!(kept(2, reset + 18_000), 2, "of the next window");
        assert_eq!(kept(50, reset + 18_000), 50);
        let file = f.home.join(".overlord/claude-quotas.json");
        let mut stored = read_json(&file);
        stored["told_at"] = json!(crate::now_ms() - OUTDATES_FOR_MS);
        std::fs::write(&file, stored.to_string()).unwrap();
        assert_eq!(kept(10, reset + 18_000), 10, "a larger plan");
        stored["told_at"] = json!(crate::now_ms() - OUTDATES_FOR_MS);
        std::fs::write(&file, stored.to_string()).unwrap();
        assert_eq!(kept(30, reset + 9000), 30, "a window that ends sooner than it was to");
    }

    #[test]
    fn the_same_figures_told_again_are_as_old_as_they_were() {
        let f = Fixture::new("capture-same");
        let file = f.home.join(".overlord/claude-quotas.json");
        let tell = |used: u32| {
            let limits =
                json!({"rate_limits": {"five_hour": {"used_percentage": used, "resets_at": 9_999_999_999u64}}});
            run_statusline_with(&f.home, &f.claude_json, limits.to_string().as_bytes());
            read_json(&file)["updated_at"].as_u64().unwrap()
        };
        tell(20);
        let mut stored = read_json(&file);
        stored["updated_at"] = json!(1000);
        std::fs::write(&file, stored.to_string()).unwrap();
        assert_eq!(tell(20), 1000);
        assert!(tell(21) > 1000);
    }

    #[test]
    fn capture_stores_rate_limits_and_redacts_unrelated_fields() {
        let f = Fixture::new("capture");
        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, false).unwrap();
        let payload = json!({
            "rate_limits": { "five_hour": { "used_percentage": 25, "resets_at": 1900000000 } },
            "secret": "must-not-be-stored",
        });
        run_statusline_with(&f.home, &f.claude_json, payload.to_string().as_bytes());
        let captured_str = std::fs::read_to_string(f.home.join(".overlord/claude-quotas.json")).unwrap();
        assert!(!captured_str.contains("must-not-be-stored"));
        let captured: Value = serde_json::from_str(&captured_str).unwrap();
        assert_eq!(captured["account_id"], json!("account-one"));
        assert_eq!(captured["rate_limits"], payload["rate_limits"]);
    }

    #[test]
    fn uninstall_with_missing_backup_removes_wrapper_entry() {
        let f = Fixture::new("missing-backup");
        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, false).unwrap();
        std::fs::remove_file(f.home.join(".overlord/claude-statusline-original.json")).unwrap();
        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, true).unwrap();
        assert_eq!(read_json(&f.settings_path), json!({"unrelated": true}));
    }

    #[test]
    fn symlinked_settings_retain_symlink_and_permissions() {
        let f = Fixture::new("symlink");
        let dotfiles = f.home.join("dotfiles");
        std::fs::create_dir_all(&dotfiles).unwrap();
        let target = dotfiles.join("claude-settings.json");
        std::fs::write(&target, json!({"statusLine": f.original}).to_string()).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::remove_file(&f.settings_path).unwrap();
        symlink(&target, &f.settings_path).unwrap();

        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, false).unwrap();
        assert!(f.settings_path.is_symlink());
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);

        run_install_with(&f.home, &f.claude_dir, &f.fake_exe, true).unwrap();
        assert!(f.settings_path.is_symlink());
        assert_eq!(read_json(&target), json!({"statusLine": f.original}));
    }

    #[test]
    fn install_without_claude_dir_does_not_create_it() {
        let f = Fixture::new("no-dir");
        let empty_home = f.base.join("empty");
        std::fs::create_dir_all(&empty_home).unwrap();
        run_install_with(&empty_home, &empty_home.join(".claude"), &f.fake_exe, false).unwrap();
        assert!(!empty_home.join(".claude").exists());
    }
}
