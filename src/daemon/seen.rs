//! Seen-state persistence and idle-settle debouncing for unseen badges.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::scan::Session;
use crate::fs_util::{lock, write_atomic_private};

pub(super) fn stop_fingerprint(s: &Session) -> Option<String> {
    if !s.has_agent() {
        return (s.bell > 0).then(|| format!("bell|shell|{}", s.bell));
    }
    let state = s.state.as_ref().map(|x| x.kind).unwrap_or("running");
    let stopped = matches!(state, "idle" | "needs_you" | "error") || s.pending_questions > 0;
    if !stopped {
        return (state == "running" && s.bell > 0).then(|| format!("bell|running|{}", s.bell));
    }
    // The end of a Claude Code turn is told by its transcript, and later by its status too.
    let source = match s.state.as_ref().map_or("", |x| x.source) {
        "claude_turn_ended" => "claude_session",
        source => source,
    };
    // These synthesize `since` in memory (reset on restart or title resize), so exclude it
    // from the fingerprint to prevent false unseen re-triggers.
    let since = if matches!(source, "codex_title" | "codex_server") || (source, state) == ("claude_session", "idle") {
        0
    } else {
        s.state.as_ref().map_or(0, |x| x.since)
    };
    let started = s.task.as_ref().map_or(0, |t| t.started_at);
    let finished = s.task.as_ref().and_then(|t| t.finished_at).unwrap_or(0);
    let resp = s.latest_response.as_deref().unwrap_or("");
    // Exclude `s.bell` from stopped-agent fingerprints so a trailing bell arriving after
    // `/api/seen` never flips an already-acknowledged turn back to `unseen`.
    Some(format!(
        "{source}|{state}|{since}|{started}|{finished}|{}|{resp}",
        s.pending_questions
    ))
}

pub(super) fn load_seen() -> HashMap<String, String> {
    std::fs::read(crate::state_file("seen.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub(super) fn save_seen(seen: &Mutex<HashMap<String, String>>) {
    let path = crate::state_file("seen.json");
    static WRITE: Mutex<()> = Mutex::new(());
    let _guard = lock(&WRITE);
    let bytes = {
        let map = lock(seen);
        serde_json::to_vec(&*map)
    };
    if let Ok(bytes) = bytes {
        // It holds what agents answered.
        let _ = write_atomic_private(&path, &bytes);
    }
}

/// Clears `seen` entries for panes that disappeared or resumed working so their next stop is unseen.
pub(super) fn sync_seen(seen: &mut HashMap<String, String>, sessions: &[Session]) -> bool {
    // Without any pane tmux has ended, or did not answer yet since the daemon began: neither
    // must make all unread.
    if sessions.is_empty() {
        return false;
    }
    let stopped_ids: HashSet<&str> = sessions
        .iter()
        .filter(|s| stop_fingerprint(s).is_some())
        .map(|s| s.pane.id.as_str())
        .collect();
    let before = seen.len();
    seen.retain(|pane, _| stopped_ids.contains(pane.as_str()));
    seen.len() != before
}

/// Require a newly-idle agent to remain quietly idle for this long before
/// lighting up the unseen blue dot, preventing false alerts on brief sub-turn gaps.
const IDLE_SETTLE: Duration = Duration::from_millis(3500);
const BELL_BYPASS_WINDOW: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct IdleSettle {
    working: HashSet<String>,
    idle_since: HashMap<String, Instant>,
    last_bell: HashMap<String, u64>,
    bell_during_work: HashMap<String, Instant>,
}

impl IdleSettle {
    fn bell_bypass(&mut self, pane: &str, fresh_bell: bool, now: Instant) -> bool {
        let recent = self
            .bell_during_work
            .remove(pane)
            .is_some_and(|at| now.saturating_duration_since(at) < BELL_BYPASS_WINDOW);
        fresh_bell || recent
    }

    fn update_pane(&mut self, s: &Session, now: Instant, settling: &mut HashSet<String>) {
        let pane = &s.pane.id;
        let fresh_bell = self
            .last_bell
            .insert(pane.clone(), s.bell)
            .is_some_and(|prev| s.bell > prev);
        let kind = s.state.as_ref().map(|x| x.kind).unwrap_or("running");
        if kind == "working" {
            self.working.insert(pane.clone());
            self.idle_since.remove(pane);
            if fresh_bell {
                self.bell_during_work.insert(pane.clone(), now);
            }
            return;
        }
        if kind != "idle" || s.pending_questions > 0 || self.bell_bypass(pane, fresh_bell, now) {
            self.working.remove(pane);
            self.idle_since.remove(pane);
            return;
        }
        if self.working.remove(pane) {
            self.idle_since.insert(pane.clone(), now);
        }
        if let Some(&since) = self.idle_since.get(pane) {
            if now.saturating_duration_since(since) < IDLE_SETTLE {
                settling.insert(pane.clone());
            } else {
                self.idle_since.remove(pane);
            }
        }
    }

    pub(super) fn update(&mut self, sessions: &[Session], now: Instant) -> HashSet<String> {
        let mut live = HashSet::new();
        let mut settling = HashSet::new();
        for s in sessions {
            if s.has_agent() {
                live.insert(s.pane.id.as_str());
                self.update_pane(s, now, &mut settling);
            }
        }
        self.working.retain(|p| live.contains(p.as_str()));
        self.idle_since.retain(|p, _| live.contains(p.as_str()));
        self.last_bell.retain(|p, _| live.contains(p.as_str()));
        self.bell_during_work.retain(|p, _| live.contains(p.as_str()));
        settling
    }
}
