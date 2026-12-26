//! Keyboard and tmux prefix-command input handling (`/api/keys`).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, json_resp, with_mutation};
use super::scan::Session;
use crate::fs_util::lock;
use crate::tmux;

/// Keys the dashboard may send (tmux key names). Digits/arrows answer TUI menus; BTab cycles modes.
const ALLOWED_KEYS: &[&str] = &[
    "Enter", "Escape", "C-c", "Up", "Down", "Left", "Right", "S-Up", "S-Down", "S-Left", "S-Right", "Home", "End",
    "PPage", "NPage", "BSpace", "DC", "C-a", "C-b", "C-d", "C-e", "C-f", "C-g", "C-h", "C-i", "C-j", "C-k", "C-l",
    "C-m", "C-n", "C-o", "C-p", "C-q", "C-r", "C-s", "C-t", "C-u", "C-v", "C-w", "C-x", "C-y", "C-z", "C-]", "C-\\",
    "C-^", "C-Space", "Tab", "BTab", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];
/// Raw text becomes the arguments of one tmux command, so it stays short.
const MAX_RAW_BYTES: usize = 16 * 1024;
/// A paste goes through a tmux buffer instead. The dashboard refuses a longer one itself.
const MAX_PASTE_BYTES: usize = 1024 * 1024;
/// Room for a paste of that size once JSON has escaped its line breaks and quotes.
const MAX_BODY_BYTES: usize = 4 * MAX_PASTE_BYTES;

/// Ctrl+B, as the terminal's own keyboard types it.
const PREFIX: &str = "\x02";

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
    /// Send only while the pane still runs the agent session the caller means.
    #[serde(default)]
    expect_session_id: Option<String>,
    /// Send only while the agent in the pane waits for a new message.
    #[serde(default)]
    expect_idle: bool,
}

/// Whether `pane` runs an agent whose session is `expected`: after a CLI exits, its
/// pane is a shell that would execute whatever was meant for the agent. A session
/// attributed to the pane by a guess (`approx`) is not proof: a CLI that has written
/// no transcript yet is reported with the previous session of its directory.
pub(super) fn runs_session(sessions: &[Session], pane: &str, expected: &str) -> bool {
    sessions.iter().any(|s| {
        s.pane.id == pane
            && s.has_agent()
            && s.state
                .as_ref()
                .is_some_and(|state| !state.approx && state.session_id.as_deref() == Some(expected))
    })
}

/// Why the agent in `pane` would not take input as a new message, if it would not:
/// what is typed while it works is queued into the running turn, and at a question
/// or an approval prompt it is the answer.
pub(super) fn idle_refusal(sessions: &[Session], pane: &str) -> Option<&'static str> {
    let Some(s) = sessions.iter().find(|s| s.pane.id == pane && s.has_agent()) else {
        return Some("pane does not run an agent");
    };
    match s.state.as_ref() {
        None => Some("agent state is unknown"),
        Some(state) if state.approx => Some("agent state is a guess"),
        Some(state) if state.kind != "idle" => Some("agent is not idle"),
        Some(_) if s.pending_questions > 0 => Some("agent waits for an answer"),
        Some(_) => None,
    }
}

/// What one request types, or a part of it.
#[derive(Clone, Copy)]
struct Press<'a> {
    pane: &'a str,
    text: Option<&'a str>,
    key: Option<&'a str>,
    raw: bool,
    submit: bool,
}

impl<'a> Press<'a> {
    fn is_prefix(&self) -> bool {
        match (self.text, self.key) {
            (None, key) => key == Some("C-b"),
            (text, None) => self.raw && !self.submit && text == Some(PREFIX),
            _ => false,
        }
    }

    /// The key behind the prefix, and the text typed so soon after it that it came along.
    fn command(&self) -> Option<(&'a str, &'a str)> {
        match (self.text, self.key) {
            (Some(text), None) if self.raw && !self.submit => {
                Some(text.split_at(text.chars().next().map_or(0, char::len_utf8)))
            }
            (Some(text), None) if !self.submit => Some((text, "")),
            (None, Some(key)) => Some((key, "")),
            _ => None,
        }
    }

    /// Keys typed while an earlier one was on its way arrive as one text, the prefix among them.
    fn parts(self) -> Vec<Self> {
        match self.text {
            Some(text) if self.raw && !self.submit && self.key.is_none() && text.contains(PREFIX) => text
                .split_inclusive(PREFIX)
                .flat_map(|part| match part.strip_suffix(PREFIX) {
                    Some(before) => [before, PREFIX],
                    None => [part, ""],
                })
                .filter(|part| !part.is_empty())
                .map(|part| Self {
                    text: Some(part),
                    ..self
                })
                .collect(),
            _ => vec![self],
        }
    }
}

/// tmux takes only so long a command, and each byte is a word of it. An error tells whether
/// a part has arrived all the same.
fn send_raw(pane: &str, text: &str) -> Result<(), (bool, String)> {
    const PART: usize = 512;
    let mut rest = text;
    while !rest.is_empty() {
        let (part, after) = rest.split_at(rest.floor_char_boundary(PART));
        tmux::send_bytes(pane, part.as_bytes()).map_err(|e| (rest.len() < text.len() || tmux::may_have_run(&e), e))?;
        rest = after;
    }
    Ok(())
}

fn send_text(pane: &str, text: &str, raw: bool, submit: bool) -> (bool, Result<(), String>) {
    let res = if raw {
        send_raw(pane, text)
    } else {
        tmux::paste(pane, text).map_err(|e| (tmux::may_have_run(&e), e))
    };
    if let Err((mutated, e)) = res {
        return (mutated, Err(e));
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
        with_mutation(req, MAX_BODY_BYTES, |k: KeysReq| {
            if let Err(refusal) = self.known_pane(&k.pane) {
                return refusal;
            }
            match self.dispatch_keys(&k) {
                Ok(()) => json_resp(200, &json!({ "ok": true })),
                Err((code, e)) => err(code, &e),
            }
        })
    }

    /// With `expect_session_id` or `expect_idle`, re-detects the pane under the input
    /// lock and refuses input the named agent session would not receive, or would not
    /// receive as a new message.
    fn check_expectations(&self, k: &KeysReq) -> Result<(), (u16, String)> {
        if k.expect_session_id.is_none() && !k.expect_idle {
            return Ok(());
        }
        // Copy mode and its kin take the keys themselves instead of the agent.
        match tmux::screen_info(&k.pane) {
            Ok(info) if info.mode.is_empty() => {}
            Ok(_) => return Err((409, "pane is in a tmux mode".into())),
            Err(e) => return Err((409, e)),
        }
        self.invalidate_scan();
        let sessions = self.cached_scan();
        if self.scan_is_outdated() {
            return Err((409, tmux::NO_ANSWER.into()));
        }
        if let Some(expected) = k.expect_session_id.as_deref()
            && !runs_session(&sessions, &k.pane, expected)
        {
            return Err((409, "pane does not run the expected session".into()));
        }
        if k.expect_idle
            && let Some(why) = idle_refusal(&sessions, &k.pane)
        {
            return Err((409, why.into()));
        }
        Ok(())
    }

    fn pane_input_lock(&self, pane: &str) -> Arc<Mutex<VecDeque<String>>> {
        let mut map = lock(&self.input);
        if map.len() >= 128 && !map.contains_key(pane) {
            map.retain(|_, v| Arc::strong_count(v) > 1);
        }
        Arc::clone(
            map.entry(pane.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(VecDeque::new()))),
        )
    }

    fn dispatch_keys(&self, k: &KeysReq) -> Result<(), (u16, String)> {
        let pane_lock = self.pane_input_lock(&k.pane);
        let mut recent = lock(&pane_lock);
        let id = k.id.as_deref().filter(|id| !id.is_empty() && id.len() <= 80);
        if id.is_some_and(|id| recent.iter().any(|seen| seen == id)) {
            return Ok(());
        }
        self.check_expectations(k)?;
        crate::live::expect_copy(&k.pane);
        let (mutated, res) = self.send(k);
        if mutated {
            crate::live::invalidate(&k.pane);
        }
        if let Some(id) = id.filter(|_| mutated || res.is_ok()) {
            if recent.len() == 256 {
                recent.pop_front();
            }
            recent.push_back(id.to_string());
        }
        res.map_err(|e| (400, e))
    }

    /// Takes the prefix, and the command behind it. Nothing where the press is an ordinary one.
    fn handle_prefix(&self, press: &Press) -> Option<(bool, Result<(), String>)> {
        const PREFIX_TTL: Duration = Duration::from_secs(3);
        let had_prefix = {
            let mut map = lock(&self.prefix);
            map.remove(press.pane).is_some_and(|at| at.elapsed() < PREFIX_TTL)
        };
        if press.is_prefix() && !had_prefix {
            lock(&self.prefix).insert(press.pane.to_string(), Instant::now());
            return Some((false, Ok(())));
        }
        if press.is_prefix() || !had_prefix {
            return None;
        }
        if let Some((command, rest)) = press.command()
            && let Some(res) = crate::viewport::run_prefix_command(press.pane, command)
        {
            if res.is_ok() {
                self.invalidate_scan();
            }
            return Some((true, res.and_then(|()| send_raw(press.pane, rest).map_err(|(_, e)| e))));
        }
        let _ = tmux::send_key(press.pane, "C-b");
        None
    }

    fn send_press(&self, press: &Press) -> (bool, Result<(), String>) {
        if let Some(handled) = self.handle_prefix(press) {
            return handled;
        }
        let mut mutated = false;
        if let Some(text) = press.text {
            let (did_mutate, res) = send_text(press.pane, text, press.raw, press.submit);
            mutated = did_mutate;
            if res.is_err() {
                return (mutated, res);
            }
        }
        if let Some(key) = press.key {
            if let Err(e) = tmux::send_key(press.pane, key) {
                return (mutated || tmux::may_have_run(&e), Err(e));
            }
            mutated = true;
        }
        (mutated, Ok(()))
    }

    fn send(&self, k: &KeysReq) -> (bool, Result<(), String>) {
        let text = k.text.as_deref().filter(|t| !t.is_empty());
        let limit = if k.raw { MAX_RAW_BYTES } else { MAX_PASTE_BYTES };
        if text.is_some_and(|t| t.len() > limit) {
            return (false, Err("text too long".into()));
        }
        if k.key.as_deref().is_some_and(|key| !ALLOWED_KEYS.contains(&key)) {
            return (false, Err("key not allowed".into()));
        }
        let press = Press {
            pane: &k.pane,
            text,
            key: k.key.as_deref(),
            raw: k.raw,
            submit: k.submit,
        };
        let mut mutated = false;
        for part in press.parts() {
            let (did_mutate, res) = self.send_press(&part);
            mutated |= did_mutate;
            if res.is_err() {
                return (mutated, res);
            }
        }
        (mutated, Ok(()))
    }
}
