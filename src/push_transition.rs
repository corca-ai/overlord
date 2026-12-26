//! What a change between two looks at a pane is worth telling, and how often.
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const PUSH_DEDUP_WINDOW: Duration = Duration::from_secs(30);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PaneSnapshot {
    pub agent: String,
    pub cwd: String,
    pub state: String,
    pub pending: u64,
    pub bell: u64,
    pub is_shell: bool,
    pub proj: String,
    pub preview: String,
    /// When the pane entered `state`, by its own host's clock.
    pub state_at: Option<u64>,
    /// The conversation of the agent, if its host knows.
    pub session: Option<String>,
    /// When the agent's latest turn began.
    pub turn_at: Option<u64>,
    /// Whether nobody has looked at the pane since it stopped.
    pub unseen: bool,
}

fn session_preview(v: &Value) -> String {
    ["activity", "latest_response", "message"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
        .unwrap_or("")
        .chars()
        .take(140)
        .collect()
}

pub(crate) fn snapshot_from_session(v: &Value) -> Option<(String, PaneSnapshot)> {
    let agent = v.get("agent").and_then(Value::as_str).unwrap_or("shell").to_string();
    let is_shell = agent == "shell";
    let pane = v.get("pane")?.as_str()?.to_string();
    let state = v.get("state").and_then(Value::as_str).unwrap_or("idle").to_string();
    let pending = v
        .get("pending_questions")
        .or_else(|| v.get("pendingQuestions"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let bell = v.get("bell").and_then(Value::as_u64).unwrap_or(0);
    let cwd = v.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
    let proj = cwd.rsplit('/').next().unwrap_or(&cwd).to_string();
    Some((
        pane,
        PaneSnapshot {
            agent,
            cwd,
            state,
            pending,
            bell,
            is_shell,
            proj,
            preview: session_preview(v),
            state_at: v.get("state_at").and_then(Value::as_u64),
            session: v.get("session_id").and_then(Value::as_str).map(String::from),
            turn_at: v.pointer("/task/started_at").and_then(Value::as_u64),
            unseen: v.get("unseen").and_then(Value::as_bool).unwrap_or(true),
        },
    ))
}

pub(crate) fn is_active_state(state: &str) -> bool {
    state == "working"
}

fn notif_body(preview: &str, fallback: &str) -> String {
    if preview.is_empty() { fallback } else { preview }.to_string()
}

fn is_newer(now: Option<u64>, before: Option<u64>) -> bool {
    now.zip(before).is_some_and(|(now, before)| now > before)
}

/// The agent asks again: what it asked at the look before was answered meanwhile.
fn asks_anew(prev: &PaneSnapshot, cur: &PaneSnapshot) -> bool {
    cur.state == "needs_you" && prev.state == "needs_you" && is_newer(cur.state_at, prev.state_at)
}

/// A turn began since the look before. In another conversation it may be of any age.
fn began_turn(prev: &PaneSnapshot, cur: &PaneSnapshot) -> bool {
    let known = prev.session.is_some() && cur.session.is_some();
    let switched = known && prev.session != cur.session;
    // The first turn of a conversation that was seen before it.
    let first = known && prev.turn_at.is_none() && cur.turn_at.is_some() && is_newer(cur.state_at, prev.state_at);
    !switched && (first || is_newer(cur.turn_at, prev.turn_at))
}

/// The agent stopped, and worked since the look before, whether or not that saw it work.
fn has_finished(prev: &PaneSnapshot, cur: &PaneSnapshot) -> bool {
    let worked = is_active_state(&prev.state) || prev.state == "needs_you" || began_turn(prev, cur);
    cur.state == "idle" && worked
}

fn agent_transition(host: &str, prev: &PaneSnapshot, cur: &PaneSnapshot) -> Option<(&'static str, String, String)> {
    let newly_needs = (cur.state == "needs_you" && prev.state != "needs_you")
        || asks_anew(prev, cur)
        || (cur.pending > 0 && prev.pending == 0);
    if newly_needs {
        return Some((
            "needs_you",
            format!("{host} · {} needs you", cur.proj),
            notif_body(&cur.preview, "Waiting for your response"),
        ));
    }
    if cur.state == "error" && prev.state != "error" {
        return Some((
            "error",
            format!("{host} · {} error", cur.proj),
            notif_body(&cur.preview, "Agent encountered an error"),
        ));
    }
    if has_finished(prev, cur) {
        return Some((
            "idle",
            format!("{host} · {} finished", cur.proj),
            notif_body(&cur.preview, "Task completed"),
        ));
    }
    None
}

pub(crate) fn transition_notification(
    host: &str,
    prev: &PaneSnapshot,
    cur: &PaneSnapshot,
) -> Option<(&'static str, String, String)> {
    if !cur.is_shell
        && let Some(hit) = agent_transition(host, prev, cur)
    {
        return Some(hit);
    }
    if cur.bell > prev.bell && cur.is_shell == prev.is_shell {
        return Some((
            "bell",
            format!("{host} · {} finished", cur.proj),
            notif_body(&cur.preview, "Terminal bell"),
        ));
    }
    None
}

#[derive(Default)]
pub(crate) struct PushDedup {
    /// Panes that already pushed during their current turn (prevents bell + log double pushes).
    pub turn_notified: HashSet<String>,
    /// Last push timestamp per pane (coalesces rapid bells and bell/log races).
    last_pushed: HashMap<String, Instant>,
}

impl PushDedup {
    pub fn reset_if_resumed(&mut self, key: &str, prev: &PaneSnapshot, cur: &PaneSnapshot) {
        let resumed = is_active_state(&cur.state) || began_turn(prev, cur);
        // It was answered, and did the rest of its work between two looks.
        let answered = prev.state == "needs_you" && cur.state == "idle" && is_newer(cur.state_at, prev.state_at);
        if (!is_active_state(&prev.state) && resumed) || asks_anew(prev, cur) || answered {
            self.forget(key);
        }
    }

    pub fn check(
        &mut self,
        key: &str,
        prev: &PaneSnapshot,
        cur: &PaneSnapshot,
        now: Instant,
    ) -> Option<(&'static str, String, String)> {
        self.reset_if_resumed(key, prev, cur);
        let host = key.split('|').next().unwrap_or("");
        let (event, title, body) = transition_notification(host, prev, cur)?;
        let urgent = matches!(event, "needs_you" | "error");
        let within_cooldown = self
            .last_pushed
            .get(key)
            .is_some_and(|t| now.saturating_duration_since(*t) < PUSH_DEDUP_WINDOW);
        // An agent writes its question down before its status says that it waits.
        let same_question =
            event == "needs_you" && cur.pending > 0 && cur.pending == prev.pending && is_active_state(&prev.state);
        if same_question && within_cooldown {
            return None;
        }
        let idle_new_bell = prev.state == "idle" && cur.state == "idle" && cur.bell > prev.bell;
        if !urgent && (within_cooldown || (self.turn_notified.contains(key) && !idle_new_bell)) {
            return None;
        }
        if !cur.is_shell && !is_active_state(&cur.state) && cur.state != "running" {
            self.turn_notified.insert(key.to_string());
        }
        self.last_pushed.insert(key.to_string(), now);
        Some((event, title, body))
    }

    /// Lets the next event of the pane through, whatever came before it.
    pub fn forget(&mut self, key: &str) {
        self.turn_notified.remove(key);
        self.last_pushed.remove(key);
    }

    pub fn retain_live(&mut self, live: &HashMap<String, PaneSnapshot>) {
        self.turn_notified.retain(|k| live.contains_key(k));
        self.last_pushed.retain(|k, _| live.contains_key(k));
    }
}
