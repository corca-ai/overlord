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

/// Somebody is at a dashboard, and did something there `idle` milliseconds ago: other devices
/// do not buzz while they are.
pub fn note_client_active(idle: u64) {
    note_client_there(idle);
    note_client_assumed();
}

/// A dashboard that has not said it closed is taken to be watched still. It may have lost
/// its network, so this delays a push but never discards one.
pub fn note_client_assumed() {
    ACTIVE_MS.store(crate::now_ms(), Ordering::Relaxed);
}

/// Somebody was at a dashboard `idle` milliseconds ago, and may have left since.
pub fn note_client_there(idle: u64) {
    let now = crate::now_ms();
    let at = now.saturating_sub(idle);
    if THERE_MS.load(Ordering::Relaxed) > now {
        THERE_MS.store(at, Ordering::Relaxed); // the clock was set back
    }
    THERE_MS.fetch_max(at, Ordering::Relaxed);
}

/// `at`, or never if that is yet to come: the clock was set back since.
fn past(at: u64, now: u64) -> u64 {
    if at <= now { at } else { 0 }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Presence {
    pub now: u64,
    pub active: u64,
    pub there: u64,
}

impl Presence {
    pub fn current() -> Self {
        // Before the clock, or what is noted meanwhile would seem to be yet to come.
        let (active, there) = (ACTIVE_MS.load(Ordering::Relaxed), THERE_MS.load(Ordering::Relaxed));
        Self::at(crate::now_ms(), active, there)
    }

    fn at(now: u64, active: u64, there: u64) -> Self {
        Self {
            now,
            active: past(active, now),
            there: past(there, now),
        }
    }

    pub fn recent(self) -> bool {
        self.active > 0 && self.now.saturating_sub(self.active) < CLIENT_ACTIVE_MS
    }
}

/// When the change from `prev` to `cur` happened. The host's clock may differ from this one,
/// but the change came after the look before.
pub(crate) fn began(prev: &PaneSnapshot, cur: &PaneSnapshot, looked: u64, now: u64) -> u64 {
    let dated = cur
        .state_at
        .filter(|at| cur.state != prev.state || prev.state_at.is_some_and(|before| *at > before));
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
        state_at: cur.state_at,
        turn_at: cur.turn_at,
        session: cur.session.clone(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_was_set_back_does_not_keep_somebody_there() {
        let before = Presence::at(5_000_000, 4_999_000, 4_999_000);
        assert!(before.recent());
        let set_back = Presence::at(1_400_000, 4_999_000, 4_999_000);
        assert!(!set_back.recent());
        assert_eq!(set_back.there, 0);
    }
}
