//! Host extension registry: built-in catalog, external discovery, live reload,
//! and cold-path execution bridged through `overlord_core`.

pub mod agent;
pub mod cli;

use crate::fs_util::lock;
use overlord_core::config::{resolve_runtime_config, to_public_extension};
use overlord_core::{
    API_VERSION, ConfigFieldType, DEFAULT_MAX_STDOUT, ExtSecrets, ExtensionEntry, ExtensionKind, ExtensionManifest,
    ExtensionsConfig, LoadedExtension, PublicExtension, StateTransition, discover_extensions, load_extensions_config,
    load_secrets, run_cli, save_extensions_config, save_secrets,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub fn config_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("OVERLORD_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/overlord")
}

pub fn extensions_dir() -> PathBuf {
    config_root().join("extensions")
}

pub fn extensions_config_path() -> PathBuf {
    config_root().join("extensions.json")
}

pub fn secrets_path() -> PathBuf {
    crate::state_file("ext-secrets.json")
}

pub fn ext_state_dir() -> PathBuf {
    crate::state_file("ext-state")
}

pub(super) fn enabled_external_agents() -> Vec<(ExtensionManifest, PathBuf, Value)> {
    let reg = lock(registry());
    reg.external
        .iter()
        .filter(|e| e.enabled && e.manifest.kind == ExtensionKind::Agent && e.missing_requires.is_empty())
        .map(|e| {
            let cfg = resolve_runtime_config(&e.manifest, &reg.cfg, &reg.secrets);
            (e.manifest.clone(), e.dir.clone(), cfg)
        })
        .collect()
}

struct BuiltinSpec {
    id: &'static str,
    kind: ExtensionKind,
    description: &'static str,
}

const BUILTINS: &[BuiltinSpec] = &[
    BuiltinSpec {
        id: "muse",
        kind: ExtensionKind::Agent,
        description: "Muse Code session registry and log",
    },
    BuiltinSpec {
        id: "opencode",
        kind: ExtensionKind::Agent,
        description: "OpenCode v2 session database",
    },
    BuiltinSpec {
        id: "muse-quota",
        kind: ExtensionKind::Quota,
        description: "Muse Code local allowances",
    },
    BuiltinSpec {
        id: "claude",
        kind: ExtensionKind::Agent,
        description: "Claude Code native session & transcript adapter",
    },
    BuiltinSpec {
        id: "codex",
        kind: ExtensionKind::Agent,
        description: "Codex rollout & TUI title adapter",
    },
    BuiltinSpec {
        id: "agy",
        kind: ExtensionKind::Agent,
        description: "Antigravity CLI log & SQLite summary adapter",
    },
    BuiltinSpec {
        id: "pi",
        kind: ExtensionKind::Agent,
        description: "Pi transcript & bridge adapter",
    },
    BuiltinSpec {
        id: "web-push",
        kind: ExtensionKind::Notifier,
        description: "VAPID RFC 8291 Web Push notifications",
    },
];

pub struct Registry {
    cfg: ExtensionsConfig,
    secrets: ExtSecrets,
    external: Vec<LoadedExtension>,
}

static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();

// An upgrade may leave old command adapters on disk. Never run both providers.
fn external_extensions(cfg: &ExtensionsConfig) -> Vec<LoadedExtension> {
    let mut external = discover_extensions(&extensions_dir(), cfg);
    external.retain(|e| !is_builtin_id(&e.manifest.id));
    external
}

impl Registry {
    fn load() -> Self {
        let cfg = load_extensions_config(&extensions_config_path());
        let secrets = load_secrets(&secrets_path());
        let external = external_extensions(&cfg);
        Self { cfg, secrets, external }
    }

    fn reload_in_place(&mut self) {
        self.cfg = load_extensions_config(&extensions_config_path());
        self.secrets = load_secrets(&secrets_path());
        self.external = external_extensions(&self.cfg);
    }

    fn builtin_public(&self) -> Vec<PublicExtension> {
        BUILTINS
            .iter()
            .map(|spec| {
                let enabled = self.cfg.extensions.get(spec.id).is_none_or(|e| e.enabled);
                PublicExtension {
                    id: spec.id.into(),
                    kind: spec.kind,
                    builtin: true,
                    enabled,
                    description: Some(spec.description.into()),
                    command: None,
                    globs: Vec::new(),
                    entry: None,
                    icon_svg: None,
                    accent_color: None,
                    missing_requires: Vec::new(),
                    last_error: None,
                    config: BTreeMap::new(),
                }
            })
            .collect()
    }

    fn all_public(&self) -> Vec<PublicExtension> {
        let mut out = self.builtin_public();
        for ext in &self.external {
            out.push(to_public_extension(ext, &self.cfg, &self.secrets, false));
        }
        out
    }
}

fn registry() -> &'static Mutex<Registry> {
    REGISTRY.get_or_init(|| Mutex::new(Registry::load()))
}

pub fn reload() -> Value {
    let mut reg = lock(registry());
    reg.reload_in_place();
    let out = json!({ "api_version": API_VERSION, "extensions": reg.all_public() });
    drop(reg);
    agent::clear_cli_cache();
    crate::push::wake_watcher();
    out
}

pub fn capabilities() -> Value {
    let reg = lock(registry());
    json!({ "api_version": API_VERSION, "extensions": reg.all_public() })
}

pub fn is_enabled(id: &str) -> bool {
    let reg = lock(registry());
    if is_builtin_id(id) {
        return reg.cfg.extensions.get(id).is_none_or(|e| e.enabled);
    }
    reg.external
        .iter()
        .any(|e| e.manifest.id == id && e.enabled && e.missing_requires.is_empty())
}

pub fn has_external_notifiers() -> bool {
    let reg = lock(registry());
    reg.external
        .iter()
        .any(|e| e.enabled && e.manifest.kind == ExtensionKind::Notifier && e.missing_requires.is_empty())
}

fn save_updated_secrets(
    current: &ExtSecrets,
    id: &str,
    secret_values: BTreeMap<String, String>,
) -> Result<Option<ExtSecrets>, String> {
    if secret_values.is_empty() {
        return Ok(None);
    }
    let mut next = current.clone();
    let sec = next.secrets.entry(id.into()).or_default();
    for (k, v) in secret_values {
        if v.is_empty() {
            sec.remove(&k);
        } else {
            sec.insert(k, v);
        }
    }
    save_secrets(&secrets_path(), &next)?;
    Ok(Some(next))
}

pub fn is_builtin_id(id: &str) -> bool {
    BUILTINS.iter().any(|b| b.id == id)
}

fn value_matches_type(val: &Value, kind: ConfigFieldType) -> bool {
    match kind {
        ConfigFieldType::Bool => val.is_boolean(),
        ConfigFieldType::String => val.is_string(),
        ConfigFieldType::Number => val.is_number(),
    }
}

fn validate_config_update(
    manifest: Option<&ExtensionManifest>,
    values: &BTreeMap<String, Value>,
    secret_values: &BTreeMap<String, String>,
) -> Result<(), String> {
    if values.is_empty() && secret_values.is_empty() {
        return Ok(());
    }
    let Some(m) = manifest else {
        return Err("built-in extension has no configurable fields".into());
    };
    for (key, val) in values {
        match m.config.get(key) {
            Some(spec) if !spec.secret && value_matches_type(val, spec.field_type) => {}
            Some(spec) if spec.secret => return Err(format!("config field {key:?} is secret; send via secrets")),
            Some(_) => return Err(format!("config field {key:?} has wrong value type")),
            None => return Err(format!("unknown config field {key:?}")),
        }
    }
    for key in secret_values.keys() {
        if !m.config.get(key).is_some_and(|s| s.secret) {
            return Err(format!("field {key:?} is not declared secret"));
        }
    }
    Ok(())
}

fn save_updated_config(
    current: &ExtensionsConfig,
    id: &str,
    is_builtin: bool,
    enabled: Option<bool>,
    values: BTreeMap<String, Value>,
) -> Result<ExtensionsConfig, String> {
    let mut next = current.clone();
    let entry = next.extensions.entry(id.into()).or_insert_with(|| ExtensionEntry {
        enabled: is_builtin,
        config: BTreeMap::new(),
    });
    if let Some(en) = enabled {
        entry.enabled = en;
    }
    entry.config.extend(values);
    save_extensions_config(&extensions_config_path(), &next)?;
    Ok(next)
}

pub fn update_extension(
    id: &str,
    enabled: Option<bool>,
    values: BTreeMap<String, Value>,
    secret_values: BTreeMap<String, String>,
) -> Result<Value, String> {
    let mut reg = lock(registry());
    let is_builtin = is_builtin_id(id);
    let ext = reg.external.iter().find(|e| e.manifest.id == id);
    if !is_builtin && ext.is_none() {
        return Err(format!("unknown extension {id:?}"));
    }
    validate_config_update(ext.map(|e| &e.manifest), &values, &secret_values)?;
    if enabled == Some(true)
        && let Some(ext) = ext
        && !ext.missing_requires.is_empty()
    {
        return Err(format!("missing dependencies: {}", ext.missing_requires.join(", ")));
    }
    let next_cfg = save_updated_config(&reg.cfg, id, is_builtin, enabled, values)?;
    if let Some(next_sec) = save_updated_secrets(&reg.secrets, id, secret_values)? {
        reg.secrets = next_sec;
    }
    reg.cfg = next_cfg;
    reg.reload_in_place();
    let out = json!({ "api_version": API_VERSION, "extensions": reg.all_public() });
    drop(reg);
    agent::clear_cli_cache();
    crate::push::wake_watcher();
    Ok(out)
}

/// Runs all enabled external `quota` extensions via stateless CLI.
pub fn collect_external_quotas() -> Vec<Value> {
    let snapshot: Vec<(ExtensionManifest, PathBuf, Value)> = {
        let reg = lock(registry());
        reg.external
            .iter()
            .filter(|e| e.enabled && e.manifest.kind == ExtensionKind::Quota && e.missing_requires.is_empty())
            .map(|e| {
                let cfg = resolve_runtime_config(&e.manifest, &reg.cfg, &reg.secrets);
                (e.manifest.clone(), e.dir.clone(), cfg)
            })
            .collect()
    };
    let mut accounts = Vec::new();
    for (manifest, dir, config) in snapshot {
        let Some(cmd) = manifest.command.as_deref() else {
            continue;
        };
        let input = json!({ "config": config, "now_ms": crate::now_ms() });
        match run_cli(&dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT) {
            Ok(v) if v.is_object() => {
                set_last_error(&manifest.id, None);
                accounts.push(v);
            }
            Ok(_) => set_last_error(&manifest.id, Some("stdout must be a JSON object".into())),
            Err(e) => set_last_error(&manifest.id, Some(e)),
        }
    }
    accounts
}

/// Dispatches a state transition to enabled external `notifier` extensions.
pub fn notify_external(event: &StateTransition) {
    let snapshot: Vec<(ExtensionManifest, PathBuf, Value)> = {
        let reg = lock(registry());
        reg.external
            .iter()
            .filter(|e| e.enabled && e.manifest.kind == ExtensionKind::Notifier && e.missing_requires.is_empty())
            .map(|e| {
                let cfg = resolve_runtime_config(&e.manifest, &reg.cfg, &reg.secrets);
                (e.manifest.clone(), e.dir.clone(), cfg)
            })
            .collect()
    };
    for (manifest, dir, config) in snapshot {
        let Some(cmd) = manifest.command.as_deref() else {
            continue;
        };
        let input = json!({ "event": event.to, "from": event.from, "host": event.host, "pane": event.pane, "agent": event.agent, "cwd": event.cwd, "message": event.message, "timestamp": event.timestamp, "config": config });
        let res = run_cli(&dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT);
        set_last_error(&manifest.id, res.err());
    }
}

fn redact_error(mut msg: String, secrets: Option<&BTreeMap<String, String>>) -> String {
    if let Some(map) = secrets {
        for secret in map.values() {
            if !secret.is_empty() {
                msg = msg.replace(secret, "[REDACTED]");
            }
        }
    }
    if msg.chars().count() > 512 {
        msg = msg.chars().take(512).collect();
        msg.push('…');
    }
    msg
}

pub(super) fn set_last_error(id: &str, err: Option<String>) {
    let mut reg = lock(registry());
    let cleaned = err.map(|m| redact_error(m, reg.secrets.secrets.get(id)));
    if let Some(ext) = reg.external.iter_mut().find(|e| e.manifest.id == id) {
        ext.last_error = cleaned;
    }
}

/// Resolves a file inside an enabled external `previewer` extension directory,
/// rejecting path traversal, dot-segments (e.g. `.git`), and symlink escapes.
pub fn resolve_previewer_asset(id: &str, rel_path: &str) -> Option<PathBuf> {
    if !overlord_core::manifest::is_valid_id(id)
        || rel_path.is_empty()
        || rel_path.starts_with('/')
        || rel_path.split('/').any(|seg| seg.is_empty() || seg.starts_with('.'))
    {
        return None;
    }
    let dir = {
        let reg = lock(registry());
        reg.external
            .iter()
            .find(|e| e.manifest.id == id && e.enabled && e.manifest.kind == ExtensionKind::Previewer)
            .map(|e| e.dir.clone())?
    };
    let root = std::fs::canonicalize(&dir).ok()?;
    let target = std::fs::canonicalize(root.join(rel_path)).ok()?;
    (target.starts_with(&root) && target.is_file()).then_some(target)
}

#[cfg(unix)]
fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn check_static_dir(dir: &Path) -> Result<(ExtensionManifest, Vec<String>), String> {
    let manifest = overlord_core::manifest::load_manifest(&dir.join("extension.json"))?;
    let missing = overlord_core::check_requires(&manifest.requires);
    if let Some(cmd) = manifest.command.as_deref()
        && let Some(first) = cmd.split_whitespace().next()
        && (first.starts_with("./") || first.starts_with('/'))
    {
        let bin = if first.starts_with('/') {
            PathBuf::from(first)
        } else {
            dir.join(first)
        };
        if !is_executable_file(&bin) {
            return Err(format!("command target missing or not executable: {}", bin.display()));
        }
    }
    if let Some(entry) = manifest.entry.as_deref() {
        let root = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
        let target =
            std::fs::canonicalize(root.join(entry)).map_err(|_| format!("previewer entry not found: {entry}"))?;
        if !target.starts_with(&root) || !target.is_file() {
            return Err(format!("previewer entry escapes extension dir: {entry}"));
        }
    }
    Ok((manifest, missing))
}
