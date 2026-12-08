//! Keyboard and tmux prefix-command input handling (`/api/keys`).

use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, json_resp, with_mutation};
use crate::fs_util::lock;
use crate::tmux;

/// Keys the dashboard may send (tmux key names). Digits/arrows answer TUI menus; BTab cycles modes.
const ALLOWED_KEYS: &[&str] = &[
    "Enter", "Escape", "C-c", "Up", "Down", "Left", "Right", "S-Up", "S-Down", "S-Left", "S-Right", "Home", "End",
    "PPage", "NPage", "BSpace", "DC", "C-a", "C-b", "C-d", "C-e", "C-f", "C-g", "C-h", "C-i", "C-j", "C-k", "C-l",
    "C-m", "C-n", "C-o", "C-p", "C-q", "C-r", "C-s", "C-t", "C-u", "C-v", "C-w", "C-x", "C-y", "C-z", "Tab", "BTab",
    "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

#[derive(Deserialize)]
struct KeysReq {
    pane: String,
    text: Option<String>,
    key: Option<String>,
    #[serde(default)]
    submit: bool,
    #[serde(default)]
    raw: bool,
    #[serde(default)]
    id: Option<String>,
}

fn is_prefix_key(k: &KeysReq) -> bool {
    let bare_text = k.text.as_deref().is_none_or(str::is_empty);
    (k.key.as_deref() == Some("C-b") && bare_text)
        || (k.key.is_none() && k.raw && !k.submit && k.text.as_deref() == Some("\x02"))
}

fn prefix_cmd(k: &KeysReq) -> Option<&str> {
    let text = k.text.as_deref().filter(|t| !t.is_empty());
    match (text, k.key.as_deref()) {
        (Some(t), None) if !k.submit => Some(t),
        (None, Some(key)) => Some(key),
        _ => None,
    }
}

fn send_text(pane: &str, text: &str, raw: bool, submit: bool) -> (bool, Result<(), String>) {
    let res = if raw {
        tmux::send_bytes(pane, text.as_bytes())
    } else {
        tmux::paste(pane, text)
    };
    if let Err(e) = res {
        return (false, Err(e));
    }
    if submit {
        std::thread::sleep(Duration::from_millis(150));
        if let Err(e) = tmux::send_key(pane, "Enter") {
            return (true, Err(e));
        }
    }
    (true, Ok(()))
}

impl Http {
    pub(super) fn api_keys(&self, req: &mut Request) -> Resp {
        with_mutation(req, 64 * 1024, |k: KeysReq| {
            if !self.is_known_pane(&k.pane) {
                return err(404, "unknown pane");
            }
            match self.dispatch_keys(&k) {
                Ok(()) => json_resp(200, &json!({ "ok": true })),
                Err(e) => err(400, &e),
            }
        })
    }

    fn dispatch_keys(&self, k: &KeysReq) -> Result<(), String> {
        let mut recent = lock(&self.input);
        let Some(id) = k.id.as_deref().filter(|id| !id.is_empty() && id.len() <= 80) else {
            let (mutated, res) = self.send(k);
            if mutated {
                crate::live::invalidate(&k.pane);
            }
            return res;
        };
        if recent.iter().any(|seen| seen == id) {
            return Ok(());
        }
        let (mutated, res) = self.send(k);
        if mutated {
            crate::live::invalidate(&k.pane);
        }
        if mutated || res.is_ok() {
            if recent.len() == 256 {
                recent.pop_front();
            }
            recent.push_back(id.to_string());
        }
        res
    }

    fn handle_prefix(&self, k: &KeysReq) -> Option<(bool, Result<(), String>)> {
        const PREFIX_TTL: Duration = Duration::from_secs(3);
        let had_prefix = {
            let mut map = lock(&self.prefix);
            map.remove(&k.pane).is_some_and(|at| at.elapsed() < PREFIX_TTL)
        };
        if is_prefix_key(k) {
            if had_prefix {
                return None;
            }
            lock(&self.prefix).insert(k.pane.clone(), Instant::now());
            return Some((false, Ok(())));
        }
        if !had_prefix {
            return None;
        }
        if let Some(res) = prefix_cmd(k).and_then(|cmd| crate::viewport::run_prefix_command(&k.pane, cmd)) {
            if res.is_ok() {
                self.invalidate_scan();
            }
            return Some((true, res));
        }
        let _ = tmux::send_key(&k.pane, "C-b");
        None
    }

    fn send(&self, k: &KeysReq) -> (bool, Result<(), String>) {
        let text = k.text.as_deref().filter(|t| !t.is_empty());
        if text.is_some_and(|t| t.len() > 16 * 1024) {
            return (false, Err("text too long".into()));
        }
        if k.key.as_deref().is_some_and(|key| !ALLOWED_KEYS.contains(&key)) {
            return (false, Err("key not allowed".into()));
        }
        if let Some(handled) = self.handle_prefix(k) {
            return handled;
        }
        let mut mutated = false;
        if let Some(text) = text {
            let (did_mutate, res) = send_text(&k.pane, text, k.raw, k.submit);
            mutated = did_mutate;
            if let Err(e) = res {
                return (mutated, Err(e));
            }
        }
        if let Some(key) = k.key.as_deref() {
            if let Err(e) = tmux::send_key(&k.pane, key) {
                return (mutated, Err(e));
            }
            mutated = true;
        }
        (mutated, Ok(()))
    }
}
