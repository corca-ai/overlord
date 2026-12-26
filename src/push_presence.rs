//! Whether somebody is at a dashboard, and what is held back while they are: it is told once
//! they have left, unless they were still there when it happened or have looked at it since.
use crate::push::Message;
use crate::push_transition::{PaneSnapshot, is_active_state};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

const CLIENT_ACTIVE_MS: u64 = 12_000;

/// Until when somebody was at a dashboard, as far as anyone knows.
static ACTIVE_MS: AtomicU64 = AtomicU64::new(0);
/// When a dashboard last said so itself.
static THERE_MS: AtomicU64 = AtomicU64::new(0);

/// Records explicit user interaction (keys, pointer, seen, file save) so active
/// sessions do not buzz other devices while the user is right there.
pub fn note_client_active() {
    note_client_there();
    note_client_assumed();
}

/// A dashboard that has not said it closed is taken to be watched still. It may have lost
/// its network, so this delays a push but never discards one.
pub fn note_client_assumed() {
    ACTIVE_MS.store(crate::now_ms(), Ordering::Relaxed);
}

/// Somebody was at a dashboard until now, and may just have left.
pub fn note_client_there() {
    THERE_MS.store(crate::now_ms(), Ordering::Relaxed);
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Presence {
    pub now: u64,
    pub active: u64,
    pub there: u64,
}

impl Presence {
    pub fn current() -> Self {
        Self {
            now: crate::now_ms(),
            active: ACTIVE_MS.load(Ordering::Relaxed),
            there: THERE_MS.load(Ordering::Relaxed),
        }
    }

    pub fn recent(self) -> bool {
        self.active > 0 && self.now.saturating_sub(self.active) < CLIENT_ACTIVE_MS
    }
}

/// When the change from `prev` to `cur` happened. The host's clock may differ from this one,
/// but the change came after the look before.
pub(crate) fn began(prev: &PaneSnapshot, cur: &PaneSnapshot, looked: u64, now: u64) -> u64 {
    let dated = cur.state_at.filter(|_| cur.state != prev.state);
    dated.map_or(now, |at| at.max(looked).min(now))
}

/// What to compare `cur` with when its host was not asked while somebody was at a dashboard:
/// a state entered after they left at `left` ends work that nobody saw end, and everything
/// before that they could see for themselves.
pub(crate) fn since_left(prev: &PaneSnapshot, cur: &PaneSnapshot, left: u64) -> PaneSnapshot {
    let after = !prev.is_shell && cur.state_at.is_some_and(|at| at > left);
    PaneSnapshot {
        state: if after { "working".into() } else { cur.state.clone() },
        bell: cur.bell,
        ..prev.clone()
    }
}

struct HeldEvent {
    message: Message,
    state: String,
    asks: bool,
    at: u64,
}

/// The latest event of each pane that nobody was told of yet.
#[derive(Default)]
pub(crate) struct Held(HashMap<String, HeldEvent>);

impl Held {
    pub fn hold(&mut self, key: String, message: Message, cur: &PaneSnapshot, at: u64) {
        let event = HeldEvent {
            message,
            state: cur.state.clone(),
            asks: cur.pending > 0,
            at,
        };
        self.0.insert(key, event);
    }

    /// The pane's event, if it is still news now that nobody is at a dashboard.
    pub fn release(&mut self, key: &str, cur: &PaneSnapshot, presence: Presence) -> Option<Message> {
        let event = self.0.get(key)?;
        let over = is_active_state(&cur.state) && !event.asks;
        let changed = over || cur.state != event.state || (event.asks && cur.pending == 0);
        if changed || presence.there > event.at {
            self.0.remove(key);
            return None;
        }
        if presence.recent() {
            return None;
        }
        self.0.remove(key).filter(|_| cur.unseen).map(|event| event.message)
    }

    pub fn drop_pane(&mut self, key: &str) {
        self.0.remove(key);
    }

    pub fn retain_live(&mut self, live: &HashMap<String, PaneSnapshot>) {
        self.0.retain(|key, _| live.contains_key(key));
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
