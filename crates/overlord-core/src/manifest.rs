//! Extension manifest (`extension.json`) schema and static validation.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const API_VERSION: u32 = 1;
const MIN_AGENT_POLL_MS: u64 = 5_000;
const MAX_TIMEOUT_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtensionKind {
    Agent,
    Quota,
    Notifier,
    Previewer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigFieldType {
    Bool,
    String,
    Number,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigFieldSpec {
    #[serde(rename = "type")]
    pub field_type: ConfigFieldType,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessMatch {
    #[serde(default)]
    pub argv_contains: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub api_version: u32,
    pub id: String,
    pub kind: ExtensionKind,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default)]
    pub poll_ms: Option<u64>,
    #[serde(default)]
    pub process_match: Option<ProcessMatch>,
    #[serde(default)]
    pub globs: Vec<String>,
    #[serde(default)]
    pub icon_svg: Option<String>,
    #[serde(default)]
    pub accent_color: Option<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub config: BTreeMap<String, ConfigFieldSpec>,
}

fn default_timeout_ms() -> u64 {
    5_000
}

pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

fn validate_kind_fields(m: &ExtensionManifest) -> Result<(), String> {
    match m.kind {
        ExtensionKind::Previewer => {
            let entry = m.entry.as_deref().unwrap_or("");
            if entry.is_empty() || entry.contains("..") || entry.starts_with('/') {
                return Err("previewer requires a relative entry path".into());
            }
            if m.globs.is_empty() {
                return Err("previewer requires at least one glob pattern".into());
            }
        }
        ExtensionKind::Quota | ExtensionKind::Notifier => {
            if m.command.as_deref().is_none_or(|c| c.trim().is_empty()) {
                return Err("quota/notifier extension requires a non-empty command".into());
            }
        }
        ExtensionKind::Agent => {
            if let Some(ms) = m.poll_ms
                && ms < MIN_AGENT_POLL_MS
            {
                return Err(format!("agent poll_ms must be >= {MIN_AGENT_POLL_MS}"));
            }
        }
    }
    Ok(())
}

impl ExtensionManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.api_version != API_VERSION {
            return Err(format!(
                "unsupported api_version {} (expected {API_VERSION})",
                self.api_version
            ));
        }
        if !is_valid_id(&self.id) {
            return Err(format!("invalid extension id {:?}", self.id));
        }
        if self.timeout_ms == 0 || self.timeout_ms > MAX_TIMEOUT_MS {
            return Err(format!("timeout_ms must be in 1..={MAX_TIMEOUT_MS}"));
        }
        validate_kind_fields(self)
    }
}

pub fn load_manifest(path: &Path) -> Result<ExtensionManifest, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let manifest: ExtensionManifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("parse {}: {e}", path.display()))?;
    manifest.validate()?;
    Ok(manifest)
}

/// Where an extension finds its programs: `PATH`, and what a login shell usually adds to it,
/// which a service is started without.
pub(crate) fn program_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        dirs.push(std::path::PathBuf::from(home).join(".local/bin"));
    }
    dirs.push(std::path::PathBuf::from("/opt/homebrew/bin"));
    dirs.push(std::path::PathBuf::from("/usr/local/bin"));
    dirs
}

/// Returns the names from `requires` of programs that are not found.
pub fn check_requires(requires: &[String]) -> Vec<String> {
    let dirs = program_dirs();
    requires
        .iter()
        .filter(|bin| !dirs.iter().any(|dir| is_executable(&dir.join(bin.as_str()))))
        .cloned()
        .collect()
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
