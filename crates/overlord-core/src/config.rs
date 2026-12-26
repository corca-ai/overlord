//! Extension discovery, opt-in enablement, and physically separated secret storage.

use crate::manifest::{ConfigFieldSpec, ExtensionKind, ExtensionManifest, check_requires, load_manifest};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtensionEntry {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub config: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtensionsConfig {
    #[serde(default)]
    pub extensions: BTreeMap<String, ExtensionEntry>,
}

/// Physically separated secrets file (`~/.overlord/ext-secrets.json`, `0600`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExtSecrets {
    #[serde(default)]
    pub secrets: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Clone, Debug)]
pub struct LoadedExtension {
    pub manifest: ExtensionManifest,
    pub dir: PathBuf,
    pub enabled: bool,
    pub missing_requires: Vec<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicConfigField {
    pub spec: ConfigFieldSpec,
    pub value: Option<Value>,
    pub configured: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicExtension {
    pub id: String,
    pub kind: ExtensionKind,
    pub builtin: bool,
    pub enabled: bool,
    pub description: Option<String>,
    pub command: Option<String>,
    pub globs: Vec<String>,
    pub entry: Option<String>,
    pub icon_svg: Option<String>,
    pub accent_color: Option<String>,
    pub missing_requires: Vec<String>,
    pub last_error: Option<String>,
    pub config: BTreeMap<String, PublicConfigField>,
}

pub fn load_extensions_config(path: &Path) -> ExtensionsConfig {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// A file that could not be read counted as empty. Written over, all it holds would be gone.
fn check_readable<T: serde::de::DeserializeOwned>(path: &Path) -> Result<(), String> {
    let problem = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => e.to_string(),
        Ok(bytes) if bytes.trim_ascii().is_empty() => return Ok(()),
        Ok(bytes) => match serde_json::from_slice::<T>(&bytes) {
            Ok(_) => return Ok(()),
            Err(e) => e.to_string(),
        },
    };
    Err(format!(
        "{} is damaged, repair or remove it first: {problem}",
        path.display()
    ))
}

pub fn save_extensions_config(path: &Path, cfg: &ExtensionsConfig) -> Result<(), String> {
    check_readable::<ExtensionsConfig>(path)?;
    let bytes = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes, false).map_err(|e| e.to_string())
}

pub fn load_secrets(path: &Path) -> ExtSecrets {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_secrets(path: &Path, secrets: &ExtSecrets) -> Result<(), String> {
    check_readable::<ExtSecrets>(path)?;
    let bytes = serde_json::to_vec_pretty(secrets).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes, true).map_err(|e| e.to_string())
}

fn load_one_extension(dir: PathBuf, cfg: &ExtensionsConfig, seen: &mut HashSet<String>) -> Option<LoadedExtension> {
    let name = dir.file_name().and_then(|s| s.to_str())?;
    if name.starts_with('.') {
        return None;
    }
    let manifest = load_manifest(&dir.join("extension.json")).ok()?;
    if manifest.id != name || !seen.insert(manifest.id.clone()) {
        return None;
    }
    let enabled = cfg.extensions.get(&manifest.id).is_some_and(|e| e.enabled);
    let missing_requires = check_requires(&manifest.requires);
    Some(LoadedExtension {
        manifest,
        dir,
        enabled,
        missing_requires,
        last_error: None,
    })
}

/// Scans `extensions_dir/<id>/extension.json`. Skips dot-dirs, enforces directory
/// name matching `manifest.id`, deduplicates IDs, and defaults to `enabled = false`.
pub fn discover_extensions(extensions_dir: &Path, cfg: &ExtensionsConfig) -> Vec<LoadedExtension> {
    let Ok(entries) = std::fs::read_dir(extensions_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter_map(|dir| load_one_extension(dir, cfg, &mut seen))
        .collect()
}

/// Merges non-secret and secret config values for local CLI execution.
pub fn resolve_runtime_config(ext: &ExtensionManifest, cfg: &ExtensionsConfig, secrets: &ExtSecrets) -> Value {
    let mut map = Map::new();
    let entry = cfg.extensions.get(&ext.id);
    let sec = secrets.secrets.get(&ext.id);
    for (key, spec) in &ext.config {
        if spec.secret {
            if let Some(val) = sec.and_then(|s| s.get(key)) {
                map.insert(key.clone(), Value::String(val.clone()));
            }
        } else if let Some(val) = entry.and_then(|e| e.config.get(key)) {
            map.insert(key.clone(), val.clone());
        }
    }
    Value::Object(map)
}

fn public_config_fields(
    manifest: &ExtensionManifest,
    cfg: &ExtensionsConfig,
    secrets: &ExtSecrets,
) -> BTreeMap<String, PublicConfigField> {
    let entry = cfg.extensions.get(&manifest.id);
    let sec = secrets.secrets.get(&manifest.id);
    manifest
        .config
        .iter()
        .map(|(key, spec)| {
            let (value, configured) = if spec.secret {
                (None, sec.and_then(|s| s.get(key)).is_some_and(|v| !v.is_empty()))
            } else {
                let val = entry.and_then(|e| e.config.get(key)).cloned();
                (val.clone(), val.is_some())
            };
            (
                key.clone(),
                PublicConfigField {
                    spec: spec.clone(),
                    value,
                    configured,
                },
            )
        })
        .collect()
}

/// Builds the browser-safe capability entry, never exposing `secret: true` values.
pub fn to_public_extension(
    ext: &LoadedExtension,
    cfg: &ExtensionsConfig,
    secrets: &ExtSecrets,
    builtin: bool,
) -> PublicExtension {
    PublicExtension {
        id: ext.manifest.id.clone(),
        kind: ext.manifest.kind,
        builtin,
        enabled: ext.enabled,
        description: ext.manifest.description.clone(),
        command: ext.manifest.command.clone(),
        globs: ext.manifest.globs.clone(),
        entry: ext.manifest.entry.clone(),
        icon_svg: ext.manifest.icon_svg.clone(),
        accent_color: ext.manifest.accent_color.clone(),
        missing_requires: ext.missing_requires.clone(),
        last_error: ext.last_error.clone(),
        config: public_config_fields(&ext.manifest, cfg, secrets),
    }
}

/// Puts a finished copy in the place of `path`; a private one is for this account alone.
pub fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
    write_file_mode(&tmp, bytes, private)
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

#[cfg(unix)]
fn write_file_mode(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mode = if private { 0o600 } else { 0o644 };
    let mut f = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(mode)
        .open(path)?;
    f.set_permissions(std::fs::Permissions::from_mode(mode))?;
    f.write_all(bytes)
}

#[cfg(not(unix))]
fn write_file_mode(path: &Path, bytes: &[u8], _private: bool) -> io::Result<()> {
    std::fs::write(path, bytes)
}
