//! Read-only subscription quota adapters (Codex, Claude, Google, OpenCode Go, Muse).
//! Credentials stay in this process and are never emitted in output or command argv.
mod claude;
mod codex;
mod go;
mod google;
mod muse;
mod transport;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) struct Env {
    pub(super) home: PathBuf,
    pub(super) pi_home: PathBuf,
    pub(super) codex_home: PathBuf,
    pub(super) claude_config_dir: Option<PathBuf>,
    pub(super) path_env: String,
    pub(super) now_ms: u64,
}

impl Env {
    fn current() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let pi_home = env_path("PI_CODING_AGENT_DIR").unwrap_or_else(|| home.join(".pi/agent"));
        let codex_home = env_path("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
        let claude_config_dir = env_path("CLAUDE_CONFIG_DIR");
        let existing_path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        let path_env = format!(
            "{}:/opt/homebrew/bin:/usr/local/bin:{existing_path}",
            home.join(".local/bin").display()
        );
        Self {
            home,
            pi_home,
            codex_home,
            claude_config_dir,
            path_env,
            now_ms: crate::now_ms(),
        }
    }

    pub(super) fn claude_json(&self) -> PathBuf {
        match &self.claude_config_dir {
            Some(dir) => dir.join(".claude.json"),
            None => self.home.join(".claude.json"),
        }
    }

    pub(super) fn executable(&self, name: &str) -> Option<PathBuf> {
        for dir in std::env::split_paths(&self.path_env) {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

pub(super) fn identity(provider: &str, value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    let mut hex = String::with_capacity(provider.len() + 1 + 20);
    hex.push_str(provider);
    hex.push(':');
    for b in &digest[..10] {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

pub(super) fn load_json(path: &Path) -> Value {
    let Ok(meta) = std::fs::metadata(path) else {
        return json!({});
    };
    if meta.len() > 1024 * 1024 {
        return json!({});
    }
    let Ok(bytes) = std::fs::read(path) else {
        return json!({});
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() => v,
        _ => json!({}),
    }
}

fn parse_tz_offset(tz: &str) -> Option<i64> {
    if matches!(tz, "" | "Z" | "z") {
        return Some(0);
    }
    let sign: i64 = match tz.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let body = tz.get(1..)?;
    let (hh, mm) = match body.split_once(':') {
        Some(pair) => pair,
        None if body.len() == 4 => (body.get(..2)?, body.get(2..)?),
        None => return None,
    };
    let two_digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !two_digits(hh) || !two_digits(mm) {
        return None;
    }
    let h: i64 = hh.parse().ok()?;
    let m: i64 = mm.parse().ok()?;
    ((0..=23).contains(&h) && (0..=59).contains(&m)).then_some(sign * (h * 3600 + m * 60))
}

fn parse_iso_epoch(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let secs = crate::fs_util::parse_utc_iso_secs(s.get(..19)?)?;
    let rest = s.get(19..)?;
    // Optional fractional seconds (.d+), ignored at second resolution.
    let tz = if let Some(after_dot) = rest.strip_prefix('.') {
        let digits = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        after_dot.get(digits..)?
    } else {
        rest
    };
    let offset = parse_tz_offset(tz)?;
    u64::try_from(secs - offset).ok()
}

pub(super) fn epoch(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_u64() {
        return Some(n);
    }
    if let Some(n) = v.as_i64() {
        return u64::try_from(n).ok();
    }
    if let Some(n) = v.as_f64() {
        return (n.is_finite() && n >= 0.0).then_some(n as u64);
    }
    v.as_str().and_then(parse_iso_epoch)
}

pub(super) fn window(label: &str, used: Option<f64>, reset: &Value) -> Option<Value> {
    let used = used.filter(|u| u.is_finite())?;
    let remaining = (100.0 - used).clamp(0.0, 100.0);
    Some(json!({ "label": label, "remaining": remaining, "resets_at": epoch(reset) }))
}

pub(super) fn new_account(provider: &str, key: &str, now_ms: u64) -> Value {
    json!({
        "id": identity(provider, key),
        "provider": provider,
        "windows": [],
        "banked": Value::Null,
        "banked_expires_at": Value::Null,
        "banked_expiries": [],
        "updated_at": now_ms,
        "error": Value::Null,
    })
}

/// Collects subscription quotas from all configured providers in parallel in-process.
pub fn collect() -> Value {
    let env = Env::current();
    let (r_codex, r_claude, r_google, r_go, r_muse) = std::thread::scope(|s| {
        let t1 = s.spawn(|| codex::codex(&env));
        let t2 = s.spawn(|| claude::claude(&env));
        let t3 = s.spawn(|| google::google(&env));
        let t4 = s.spawn(|| go::go(&env));
        let t5 = s.spawn(|| muse::collect(&env));
        (
            t1.join().ok().flatten(),
            t2.join().ok().flatten(),
            t3.join().ok().flatten(),
            t4.join().ok().flatten(),
            t5.join().ok().flatten(),
        )
    });
    let mut accounts: Vec<Value> = [r_codex, r_claude, r_google, r_go].into_iter().flatten().collect();
    accounts.extend(r_muse);
    accounts.extend(crate::ext::collect_external_quotas());
    limit_accounts(&mut accounts);
    json!({ "accounts": accounts, "updated_at": env.now_ms })
}

// Keep built-ins first when the feed overflows. Never hide a conflicting
// observation by cutting off the second copy of an account.
fn limit_accounts(accounts: &mut Vec<Value>) {
    if accounts.len() <= 32 {
        return;
    }
    let mut ids = std::collections::HashMap::new();
    for id in accounts.iter().filter_map(|a| a["id"].as_str()) {
        *ids.entry(id.to_owned()).or_insert(0_usize) += 1;
    }
    accounts.retain(|a| a["id"].as_str().is_some_and(|id| ids.get(id) == Some(&1)));
    accounts.truncate(32);
}

#[test]
fn muse_duplicate_beyond_cache_limit_cannot_appear_unique() {
    let mut accounts = vec![json!({"id":"muse:local"})];
    accounts.extend((0..32).map(|i| json!({"id":i.to_string()})));
    let mut unique = accounts.clone();
    limit_accounts(&mut unique);
    assert_eq!(unique.len(), 32);
    assert_eq!(unique[0]["id"], "muse:local");
    accounts.push(json!({"id":"muse:local"}));
    limit_accounts(&mut accounts);
    assert_eq!(accounts.len(), 32);
    assert!(accounts.iter().all(|a| a["id"] != "muse:local"));
}
