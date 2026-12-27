//! What agents wrote to each other and nobody has read yet.
//!
//! An inbox belongs to one process, not to a conversation: `/clear` gives an agent another
//! conversation, and what it was sent is still meant for it. Only once the process has ended
//! does the inbox pass on, to whoever goes on with its last conversation. An inbox exists
//! while it holds something; each is a file of its own, replaced as a whole.

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fs_util::{lock, write_atomic_private};
use crate::procs;

/// One message, in bytes.
pub(crate) const MAX_TEXT: usize = 2 * 1024;
/// All that waits, as it will be printed: more might not reach the agent through its tool.
const MAX_INBOX: usize = 24 * 1024;
/// How long to keep what nobody has come back for.
const KEPT_MS: u64 = 30 * 24 * 3600 * 1000;
/// How often to look whether an agent with unread messages has ended or changed its
/// conversation. Nothing is looked at while every inbox is empty.
const WATCH: Duration = Duration::from_secs(30);
/// How often to look for what has been kept too long.
const TIDY: Duration = Duration::from_secs(3600);
const MAX_WAITERS: usize = 256;

/// A process. The number alone is given anew to others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Owner {
    pub pid: i32,
    pub started: u64,
}

impl Owner {
    /// Certainly ended, rather than only not found.
    fn is_gone(self) -> bool {
        match procs::bsd_info(self.pid) {
            // Linux counts from the boot, whose time moves a little with the clock.
            Some(info) => info.start_secs.abs_diff(self.started) > 2,
            None => !procs::exists(self.pid),
        }
    }
}

/// An agent at work now, as far as its inbox is concerned.
#[derive(Clone, Debug)]
pub(crate) struct Live {
    pub owner: Owner,
    pub agent: String,
    /// The conversation it is in, once something was said there: an empty one cannot be resumed.
    pub conversation: Option<String>,
    pub name: Option<String>,
    pub project: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Message {
    from: String,
    text: String,
}

impl Message {
    fn line(&self) -> String {
        format!("{}\t{}\n", self.from, self.text)
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Inbox {
    id: String,
    owner: Owner,
    agent: String,
    conversation: Option<String>,
    name: Option<String>,
    project: Option<String>,
    /// When the owner was found to have ended.
    ended_at: Option<u64>,
    /// The number of the first message still here.
    first: u64,
    messages: Vec<Message>,
}

/// What a wait returns: every message until `upto`, and what to say once it is printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub inbox: String,
    pub owner: Owner,
    pub upto: u64,
}

pub(crate) enum Outcome {
    Messages(String, Receipt),
    TimedOut,
}

pub(crate) type Reply = Box<dyn FnOnce(Outcome) + Send>;

pub(crate) struct Waiter {
    pub owner: Owner,
    /// The command that waits. Killed, it says no goodbye.
    pub command: Owner,
    pub until: Option<Instant>,
    pub reply: Reply,
}

#[derive(Default)]
struct State {
    inboxes: Vec<Inbox>,
    waiters: Vec<Waiter>,
}

#[derive(Default)]
pub(crate) struct Inboxes {
    state: Mutex<State>,
    changed: Condvar,
}

fn file_of(id: &str) -> PathBuf {
    crate::state_file("inboxes").join(format!("{id}.json"))
}

fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::getrandom(&mut bytes).map_err(|e| e.to_string())?;
    Ok(format!("{:016x}", u64::from_le_bytes(bytes)))
}

impl Inbox {
    fn new(live: &Live) -> Result<Self, String> {
        Ok(Self {
            id: new_id()?,
            owner: live.owner,
            agent: live.agent.clone(),
            conversation: live.conversation.clone(),
            name: live.name.clone(),
            project: live.project.clone(),
            ended_at: None,
            first: 0,
            messages: Vec::new(),
        })
    }

    fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        write_atomic_private(&file_of(&self.id), &bytes).map_err(|e| e.to_string())
    }

    fn save_or_tell(&self) {
        if let Err(e) = self.save() {
            eprintln!("overlord: inbox: {e}");
        }
    }

    fn remove(&self) {
        let _ = std::fs::remove_file(file_of(&self.id));
    }

    fn size(&self) -> usize {
        self.messages.iter().map(|m| m.line().len()).sum()
    }

    fn all(&self) -> Outcome {
        let receipt = Receipt {
            inbox: self.id.clone(),
            owner: self.owner,
            upto: self.first + self.messages.len() as u64,
        };
        Outcome::Messages(self.messages.iter().map(Message::line).collect(), receipt)
    }

    /// The owner lives: it may have been given another name, or be in another conversation.
    fn follow(&mut self, live: &Live) -> bool {
        let conversation = live.conversation.clone().or_else(|| self.conversation.clone());
        let now = (conversation, live.name.clone(), live.project.clone());
        if now == (self.conversation.clone(), self.name.clone(), self.project.clone()) {
            return false;
        }
        (self.conversation, self.name, self.project) = now;
        true
    }

    fn goes_to(&self, live: &Live) -> bool {
        self.ended_at.is_some() && self.agent == live.agent && self.conversation == live.conversation
    }
}

impl State {
    fn inbox_of(&mut self, owner: Owner) -> Option<&mut Inbox> {
        self.inboxes
            .iter_mut()
            .find(|i| i.owner == owner && i.ended_at.is_none())
    }

    fn take_waiter(&mut self, owner: Owner) -> Option<Waiter> {
        let at = self.waiters.iter().position(|w| w.owner == owner)?;
        Some(self.waiters.swap_remove(at))
    }

    /// Those whose command was killed wait no more.
    fn drop_gone_waiters(&mut self) {
        self.waiters.retain(|w| !w.command.is_gone() && !w.owner.is_gone());
    }

    fn store(&mut self, live: &Live, message: Message) -> Result<(), String> {
        let known = self.inbox_of(live.owner).cloned();
        let is_new = known.is_none();
        let mut inbox = known.map_or_else(|| Inbox::new(live), Ok)?;
        inbox.messages.push(message);
        if inbox.size() > MAX_INBOX {
            return Err("their inbox is full".into());
        }
        inbox.save()?;
        if is_new {
            self.inboxes.push(inbox);
        } else if let Some(place) = self.inbox_of(live.owner) {
            *place = inbox;
        }
        Ok(())
    }

    /// Who ended, who goes on with the conversation of one that ended, and what is too old.
    fn reconcile(&mut self, lives: &[Live], now: u64) {
        for inbox in self.inboxes.iter_mut().filter(|i| i.ended_at.is_none()) {
            if inbox.owner.is_gone() {
                inbox.ended_at = Some(now);
                inbox.save_or_tell();
            } else if let Some(live) = lives.iter().find(|l| l.owner == inbox.owner)
                && inbox.follow(live)
            {
                inbox.save_or_tell();
            }
        }
        self.pass_on(lives);
        self.inboxes.retain(|i| {
            let expired = i.ended_at.is_some_and(|at| now.saturating_sub(at) >= KEPT_MS);
            if expired {
                i.remove();
            }
            !expired
        });
    }

    fn pass_on(&mut self, lives: &[Live]) {
        for live in lives.iter().filter(|l| l.conversation.is_some()) {
            // Resumed twice at once, nobody can tell which of them it is meant for.
            let same = |l: &&Live| l.agent == live.agent && l.conversation == live.conversation;
            if lives.iter().filter(same).count() > 1 || self.inbox_of(live.owner).is_some() || live.owner.is_gone() {
                continue;
            }
            if let Some(inbox) = self.inboxes.iter_mut().find(|i| i.goes_to(live)) {
                inbox.owner = live.owner;
                inbox.ended_at = None;
                inbox.follow(live);
                inbox.save_or_tell();
            }
        }
    }

    /// Whoever waits though there is something for them, as after an inbox was passed on.
    fn due(&mut self, now: Instant) -> Vec<(Reply, Outcome)> {
        let mut out = Vec::new();
        for waiter in std::mem::take(&mut self.waiters) {
            match self.inbox_of(waiter.owner).map(|i| i.all()) {
                Some(all) => out.push((waiter.reply, all)),
                None if waiter.until.is_some_and(|until| until <= now) => out.push((waiter.reply, Outcome::TimedOut)),
                None => self.waiters.push(waiter),
            }
        }
        out
    }

    /// When there is something to do again, if ever.
    fn next_look(&self, now: Instant) -> Option<Duration> {
        let waits = self.waiters.iter().filter_map(|w| w.until);
        let watch = self
            .inboxes
            .iter()
            .map(|i| if i.ended_at.is_none() { WATCH } else { TIDY });
        watch.chain(waits.map(|at| at.saturating_duration_since(now))).min()
    }
}

fn is_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("the message is empty".into());
    }
    if text.len() > MAX_TEXT {
        return Err(format!("the message is longer than {MAX_TEXT} bytes"));
    }
    if text.chars().any(|c| c.is_control() && c != '\t') {
        return Err("a message is one line without control characters".into());
    }
    Ok(())
}

impl Inboxes {
    pub(crate) fn load() -> Self {
        let files = std::fs::read_dir(crate::state_file("inboxes"))
            .into_iter()
            .flatten()
            .flatten();
        let read = |entry: std::fs::DirEntry| {
            let inbox: Inbox = serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok()?;
            (entry.path() == file_of(&inbox.id) && !inbox.messages.is_empty()).then_some(inbox)
        };
        let inboxes = files.filter_map(read).collect();
        Self {
            state: Mutex::new(State {
                inboxes,
                waiters: Vec::new(),
            }),
            changed: Condvar::new(),
        }
    }

    /// Keeps a message for `live`. The answer tells whether a wait was active at that moment.
    pub(crate) fn deliver(&self, live: &Live, from: &str, text: &str) -> Result<bool, String> {
        is_text(text)?;
        let message = Message {
            from: from.into(),
            text: text.into(),
        };
        let mut state = lock(&self.state);
        if live.owner.is_gone() {
            return Err("that agent has just ended".into());
        }
        state.drop_gone_waiters();
        state.store(live, message)?;
        let waiter = state.take_waiter(live.owner);
        let all = state.inbox_of(live.owner).map(|i| i.all());
        drop(state);
        self.changed.notify_all();
        let waited = waiter.is_some();
        if let (Some(waiter), Some(all)) = (waiter, all) {
            (waiter.reply)(all);
        }
        Ok(waited)
    }

    /// Answers at once if there is something, and otherwise when there is or time is up.
    pub(crate) fn wait(&self, waiter: Waiter) -> Result<(), &'static str> {
        let mut state = lock(&self.state);
        state.drop_gone_waiters();
        // A command waits once: asking again, it has lost the line on which it asked before.
        state.waiters.retain(|w| w.command != waiter.command);
        if state.waiters.iter().any(|w| w.owner == waiter.owner) {
            return Err("another `overlord wait` of this agent is still running");
        }
        if state.waiters.len() >= MAX_WAITERS {
            return Err("too many agents wait");
        }
        state.waiters.push(waiter);
        let due = state.due(Instant::now());
        drop(state);
        self.changed.notify_all();
        due.into_iter().for_each(|(reply, outcome)| reply(outcome));
        Ok(())
    }

    /// The messages were printed: they are not shown again. Not to be said by a former owner.
    pub(crate) fn printed(&self, receipt: &Receipt) -> bool {
        let mut state = lock(&self.state);
        let Some(inbox) = state.inbox_of(receipt.owner).filter(|i| i.id == receipt.inbox) else {
            return false;
        };
        let read = receipt.upto.saturating_sub(inbox.first);
        let read = usize::try_from(read).unwrap_or(usize::MAX).min(inbox.messages.len());
        inbox.messages.drain(..read);
        inbox.first += read as u64;
        if !inbox.messages.is_empty() {
            inbox.save_or_tell();
            return true;
        }
        inbox.remove();
        state.inboxes.retain(|i| i.id != receipt.inbox);
        true
    }

    pub(crate) fn is_empty(&self) -> bool {
        lock(&self.state).inboxes.is_empty()
    }

    pub(crate) fn reconcile(&self, lives: &[Live]) {
        let mut state = lock(&self.state);
        if state.inboxes.is_empty() {
            return;
        }
        state.reconcile(lives, crate::now_ms());
        let due = state.due(Instant::now());
        drop(state);
        due.into_iter().for_each(|(reply, outcome)| reply(outcome));
    }

    /// How many messages an agent has not read, and whether it waits for more.
    pub(crate) fn badge(&self, owner: Owner) -> (usize, bool) {
        let mut state = lock(&self.state);
        let unread = state.inbox_of(owner).map_or(0, |i| i.messages.len());
        let waiter = state.waiters.iter().find(|w| w.owner == owner);
        (unread, waiter.is_some_and(|w| !w.command.is_gone()))
    }

    /// What is kept for agents that have ended, until somebody goes on with their conversation.
    pub(crate) fn held(&self) -> Vec<Value> {
        let state = lock(&self.state);
        let held = state.inboxes.iter().filter(|i| i.ended_at.is_some());
        held.map(|i| json!({ "name": i.name, "project": i.project, "count": i.messages.len() }))
            .collect()
    }

    /// Returns once it is time to look at the agents again. Those whose time is up are told.
    pub(crate) fn until_next_look(&self) {
        let start = Instant::now();
        let mut state = lock(&self.state);
        loop {
            let now = Instant::now();
            let due = state.due(now);
            if !due.is_empty() {
                drop(state);
                due.into_iter().for_each(|(reply, outcome)| reply(outcome));
                state = lock(&self.state);
                continue;
            }
            let watched = state.inboxes.iter().any(|i| i.ended_at.is_none());
            let pause = if watched { WATCH } else { TIDY };
            if !state.inboxes.is_empty() && now.duration_since(start) >= pause {
                return;
            }
            let nap = state.next_look(now);
            state = self.sleep(state, nap);
        }
    }

    fn sleep<'a>(&'a self, state: MutexGuard<'a, State>, nap: Option<Duration>) -> MutexGuard<'a, State> {
        match nap {
            Some(nap) => {
                self.changed
                    .wait_timeout(state, nap)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            None => self.changed.wait(state).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
