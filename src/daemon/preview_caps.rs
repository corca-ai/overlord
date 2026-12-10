//! Short-lived, independently scoped capabilities for sandboxed previews.
use std::collections::HashMap;
use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tiny_http::Request;

use super::http_util::{Resp, err, json_resp, with_mutation};
use super::{Http, files_api, preview_open};
use crate::fs_util::lock;

const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_CAPABILITIES: usize = 128;

#[derive(Clone, Debug)]
enum Scope {
    View {
        pane: String,
        directory: PathBuf,
        root: Arc<File>,
    },
    Ext {
        id: String,
        directory: PathBuf,
        root: Arc<File>,
    },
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
    View(&'a str, &'a str),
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
            let (scope, target) = match scope_for(prefix, rest) {
                Ok(scope) => scope,
                Err(resp) => return resp,
            };
            let mut caps = lock(&self.preview_caps.0);
            caps.retain(|_, cap| cap.issued.elapsed() < LIFETIME);
            if caps.len() >= MAX_CAPABILITIES
                && let Some(oldest) = caps
                    .iter()
                    .min_by_key(|(_, cap)| cap.issued)
                    .map(|(key, _)| key.clone())
            {
                caps.remove(&oldest);
            }
            let key = new_view_key();
            caps.insert(
                key.clone(),
                Capability {
                    scope,
                    issued: Instant::now(),
                },
            );
            json_resp(200, &json!({"url": format!("{prefix}{key}/{target}")}))
        })
    }

    pub(super) fn sandboxed<'a>(&self, url: &'a str) -> Sandboxed<'a> {
        let path = url.split('?').next().unwrap_or("");
        let Some((prefix, tail)) = split_target(path) else {
            return Sandboxed::Refused;
        };
        let Some((key, rest)) = tail.split_once('/') else {
            return Sandboxed::Refused;
        };
        let Some(scope) = self.preview_caps.scope(key) else {
            return Sandboxed::Refused;
        };
        if prefix == "/ext/" && rest == "theme.css" && matches!(scope, Scope::Ext { .. }) {
            return Sandboxed::Theme;
        }
        match_scope(prefix, key, rest, scope)
    }
}

fn scope_for(prefix: &str, rest: &str) -> Result<(Scope, String), Resp> {
    if prefix == "/view/" {
        view_scope(rest)
    } else {
        ext_scope(rest)
    }
}

fn view_scope(rest: &str) -> Result<(Scope, String), Resp> {
    let (pane, abs) = files_api::parse_view_route(rest).ok_or_else(|| err(400, "invalid view path"))?;
    let found = files_api::locate_pane_file(&pane, &abs)?.ok_or_else(|| err(404, "no such file"))?;
    let directory = found.path.parent().ok_or_else(|| err(400, "invalid view directory"))?;
    let root = preview_open::open_root(directory).ok_or_else(|| err(404, "preview directory unavailable"))?;
    let rel = found
        .path
        .strip_prefix(directory)
        .map_err(|_| err(400, "invalid preview path"))?;
    preview_open::open_file(&root, rel).ok_or_else(|| err(404, "preview file unavailable"))?;
    let raw_pane = rest
        .split_once('/')
        .map(|(p, _)| p)
        .ok_or_else(|| err(400, "invalid view path"))?;
    let absolute = found.path.to_str().ok_or_else(|| err(400, "invalid view path"))?;
    let target = format!("{raw_pane}/{}", encode_path(absolute.trim_start_matches('/')));
    Ok((
        Scope::View {
            pane,
            directory: directory.to_path_buf(),
            root: Arc::new(root),
        },
        target,
    ))
}

fn ext_scope(rest: &str) -> Result<(Scope, String), Resp> {
    let (id, asset) = rest.split_once('/').ok_or_else(|| err(400, "invalid extension path"))?;
    if crate::ext::resolve_previewer_asset(id, asset).is_none() {
        return Err(err(404, "extension asset not found"));
    }
    let directory = crate::ext::previewer_root(id).ok_or_else(|| err(404, "extension unavailable"))?;
    let root = preview_open::open_root(&directory).ok_or_else(|| err(404, "extension directory unavailable"))?;
    preview_open::open_file(&root, Path::new(asset)).ok_or_else(|| err(404, "extension asset unavailable"))?;
    Ok((
        Scope::Ext {
            id: id.to_string(),
            directory,
            root: Arc::new(root),
        },
        rest.to_string(),
    ))
}

fn match_scope<'a>(prefix: &str, key: &'a str, rest: &'a str, scope: Scope) -> Sandboxed<'a> {
    match scope {
        Scope::View { pane, directory, .. } if prefix == "/view/" => {
            let Some((asked_pane, abs)) = files_api::parse_view_route(rest) else {
                return Sandboxed::Refused;
            };
            if asked_pane != pane || !relative_path(Path::new(&abs), &directory).is_some() {
                return Sandboxed::Refused;
            }
            Sandboxed::View(key, rest)
        }
        Scope::Ext { id, .. } if prefix == "/ext/" => {
            let Some((asked_id, asset)) = rest.split_once('/') else {
                return Sandboxed::Refused;
            };
            if asked_id != id || !valid_ext_path(Path::new(asset)) {
                return Sandboxed::Refused;
            }
            Sandboxed::Ext(key, rest)
        }
        _ => Sandboxed::Refused,
    }
}

fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn split_target(target: &str) -> Option<(&str, &str)> {
    if target.contains('?') || target.contains('#') {
        return None;
    }
    ["/view/", "/ext/"]
        .into_iter()
        .find_map(|prefix| target.strip_prefix(prefix).map(|rest| (prefix, rest)))
}

fn valid_relative(path: &Path) -> bool {
    path.components().next().is_some() && path.components().all(|part| matches!(part, Component::Normal(_)))
}

fn valid_ext_path(path: &Path) -> bool {
    valid_relative(path)
        && path.components().all(|part| match part {
            Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
            _ => false,
        })
}

fn relative_path<'a>(path: &'a Path, directory: &Path) -> Option<&'a Path> {
    let rel = path.strip_prefix(directory).ok()?;
    valid_relative(rel).then_some(rel)
}

impl Capabilities {
    fn scope(&self, key: &str) -> Option<Scope> {
        let caps = lock(&self.0);
        caps.get(key)
            .filter(|cap| cap.issued.elapsed() < LIFETIME)
            .map(|cap| cap.scope.clone())
    }

    pub(super) fn open_view(&self, key: &str, pane: &str, path: &Path) -> Option<File> {
        let Scope::View {
            pane: expected,
            directory,
            root,
        } = self.scope(key)?
        else {
            return None;
        };
        if pane != expected {
            return None;
        }
        preview_open::open_file(&root, relative_path(path, &directory)?)
    }

    pub(super) fn open_ext(&self, key: &str, id: &str, path: &Path) -> Option<File> {
        let Scope::Ext {
            id: expected,
            directory,
            root,
        } = self.scope(key)?
        else {
            return None;
        };
        if id != expected || !valid_ext_path(path) || crate::ext::previewer_root(id).as_deref() != Some(&directory) {
            return None;
        }
        preview_open::open_file(&root, path)
    }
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
                scope: Scope::Ext {
                    id: id.into(),
                    directory: PathBuf::from("/"),
                    root: Arc::new(File::open("/").unwrap()),
                },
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
                    root: Arc::new(preview_open::open_root(&directory).unwrap()),
                    directory,
                },
                issued: Instant::now(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::encode_path;

    #[test]
    fn canonical_target_encodes_url_delimiters_and_utf8() {
        assert_eq!(
            encode_path("dir/a #+%/한글.html"),
            "dir/a%20%23%2B%25/%ED%95%9C%EA%B8%80.html"
        );
    }
}
