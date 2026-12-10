//! Short-lived, independently scoped capabilities for sandboxed previews.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tiny_http::Request;

use super::http_util::{Resp, err, json_resp, with_mutation};
use super::{Http, files_api};
use crate::fs_util::lock;

const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CAPABILITIES: usize = 2048;

#[derive(Clone, Debug)]
enum Scope {
    View { pane: String, directory: PathBuf },
    Ext { id: String },
}

struct Capability {
    scope: Scope,
    issued: Instant,
}

#[derive(Default)]
pub(super) struct Capabilities(Mutex<HashMap<String, Capability>>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Issue {
    target: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Sandboxed<'a> {
    View(&'a str),
    Ext(&'a str, &'a str),
    Theme,
    Refused,
}

/// Issue credentials only through the authenticated dashboard API, never by navigation.
impl Http {
    pub(super) fn api_preview_capability(&self, req: &mut Request) -> Resp {
        with_mutation(req, 8192, |body: Issue| {
            let Some((prefix, rest)) = split_target(&body.target) else {
                return err(400, "invalid preview target");
            };
            let scope = match scope_for(prefix, rest) {
                Ok(scope) => scope,
                Err(resp) => return resp,
            };
            let mut caps = lock(&self.preview_caps.0);
            caps.retain(|_, cap| cap.issued.elapsed() < LIFETIME);
            if caps.len() >= MAX_CAPABILITIES {
                return err(429, "too many previews");
            }
            let key = new_view_key();
            caps.insert(
                key.clone(),
                Capability {
                    scope,
                    issued: Instant::now(),
                },
            );
            json_resp(200, &json!({"url": format!("{prefix}{key}/{rest}")}))
        })
    }

    pub(super) fn sandboxed<'a>(&self, url: &'a str) -> Sandboxed<'a> {
        let path = url.split('?').next().unwrap_or("");
        if path == "/ext/theme.css" {
            return Sandboxed::Theme;
        }
        let Some((prefix, tail)) = split_target(path) else {
            return Sandboxed::Refused;
        };
        let Some((key, rest)) = tail.split_once('/') else {
            return Sandboxed::Refused;
        };
        let scope = {
            let caps = lock(&self.preview_caps.0);
            match caps.get(key) {
                Some(cap) if cap.issued.elapsed() < LIFETIME => cap.scope.clone(),
                _ => return Sandboxed::Refused,
            }
        };
        match_scope(prefix, key, rest, scope)
    }
}

fn scope_for(prefix: &str, rest: &str) -> Result<Scope, Resp> {
    if prefix == "/view/" {
        let (pane, abs) = files_api::parse_view_route(rest).ok_or_else(|| err(400, "invalid view path"))?;
        let found = files_api::locate_pane_file(&pane, &abs)?.ok_or_else(|| err(404, "no such file"))?;
        let directory = found.path.parent().ok_or_else(|| err(400, "invalid view directory"))?;
        Ok(Scope::View {
            pane,
            directory: directory.to_path_buf(),
        })
    } else {
        let (id, asset) = rest.split_once('/').ok_or_else(|| err(400, "invalid extension path"))?;
        if crate::ext::resolve_previewer_asset(id, asset).is_none() {
            return Err(err(404, "extension asset not found"));
        }
        Ok(Scope::Ext { id: id.to_string() })
    }
}

fn match_scope<'a>(prefix: &str, key: &'a str, rest: &'a str, scope: Scope) -> Sandboxed<'a> {
    match scope {
        Scope::View { pane, directory } if prefix == "/view/" => {
            let Some((asked_pane, abs)) = files_api::parse_view_route(rest) else {
                return Sandboxed::Refused;
            };
            if asked_pane != pane || !safe_path(Path::new(&abs), &directory) {
                return Sandboxed::Refused;
            }
            Sandboxed::View(rest)
        }
        Scope::Ext { id } if prefix == "/ext/" => {
            let Some((asked_id, asset)) = rest.split_once('/') else {
                return Sandboxed::Refused;
            };
            if asked_id != id || crate::ext::resolve_previewer_asset(asked_id, asset).is_none() {
                return Sandboxed::Refused;
            }
            Sandboxed::Ext(key, rest)
        }
        _ => Sandboxed::Refused,
    }
}

fn split_target(target: &str) -> Option<(&str, &str)> {
    if target.contains('?') || target.contains('#') {
        return None;
    }
    ["/view/", "/ext/"]
        .into_iter()
        .find_map(|prefix| target.strip_prefix(prefix).map(|rest| (prefix, rest)))
}

fn safe_path(path: &Path, directory: &Path) -> bool {
    path.is_absolute() && std::fs::canonicalize(path).is_ok_and(|actual| actual.starts_with(directory))
}

/// 128 random bits in hex, freshly generated for each preview.
pub(super) fn new_view_key() -> String {
    let mut bytes = [0u8; 16];
    if let Err(e) = getrandom::getrandom(&mut bytes) {
        eprintln!("overlord: no random source for preview capability: {e}");
        std::process::exit(1);
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
impl Capabilities {
    pub(super) fn insert_ext(&self, key: &str, id: &str) {
        lock(&self.0).insert(
            key.into(),
            Capability {
                scope: Scope::Ext { id: id.into() },
                issued: Instant::now(),
            },
        );
    }

    pub(super) fn expire(&self, key: &str) {
        if let Some(cap) = lock(&self.0).get_mut(key) {
            cap.issued = Instant::now() - LIFETIME;
        }
    }

    pub(super) fn insert_view(&self, key: &str, pane: &str, directory: PathBuf) {
        lock(&self.0).insert(
            key.into(),
            Capability {
                scope: Scope::View {
                    pane: pane.into(),
                    directory,
                },
                issued: Instant::now(),
            },
        );
    }
}
