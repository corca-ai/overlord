//! Which agent a command was started by. A wrong guess would sign one agent's words with the
//! name of another, so there is an answer only where it is certain.

use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::scan::Session;
use crate::codex_server::{self, Seat};
use crate::file_state::codex_home;
use crate::fs_util::lock;
use crate::procs::{self, Agent};

const NOT_AN_AGENT: &str = "this command was not started by an agent in a tmux pane";
const NO_THREAD: &str = "CODEX_THREAD_ID is not set, so it is not certain which Codex this command belongs to: \
tell your user";
const SUBAGENT: &str = "you are a subagent: leave this to the main agent";
const NO_ANSWER: &str =
    "Codex's app server does not answer, so your pane is not certain: try again, then tell your user";
const NO_SEAT: &str = "Codex does not say which terminal this thread is open in, so your pane is not certain: \
tell your user, who may have to update Codex or Overlord";
const NO_PANE: &str = "the terminal that opened this thread is in no tmux pane here. If the thread was open in two, \
the first was closed: ask your user to quit Codex and go on with `codex resume`";

const MAX_ANCESTORS: usize = 32;
/// How long a Codex that did not open a thread is not asked again. The question is part of every
/// look at the sessions while messages wait, and the server may take seconds over it.
const ASK_AGAIN: Duration = Duration::from_secs(10);

/// What the command says of itself.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Caller {
    pub pid: i32,
    #[serde(default)]
    pub codex_thread: Option<String>,
}

enum Origin<'a> {
    Agent(&'a Session),
    /// Every Codex terminal of a host may share one server, which runs their commands: only the
    /// thread tells them apart, and the server knows where it was opened. `TMUX_PANE` names the pane that happened to start the server.
    CodexServer,
    Unknown,
}

fn origin<'a>(sessions: &'a [Session], pid: i32, parent: &dyn Fn(i32) -> Option<i32>) -> Origin<'a> {
    let ancestors = std::iter::successors(Some(pid), |pid| parent(*pid).filter(|p| *p > 1));
    for pid in ancestors.take(MAX_ANCESTORS) {
        if procs::is_codex_server(pid) {
            return Origin::CodexServer;
        }
        if let Some(session) = sessions.iter().find(|s| s.agent.is_some() && s.pid == pid) {
            return Origin::Agent(session);
        }
    }
    Origin::Unknown
}

/// The pane of the Codex that opened the thread. A thread open in two is that of the first.
fn by_seat(
    sessions: &[Session],
    seat: io::Result<Seat>,
    listens: impl Fn(i32, u16) -> bool,
) -> Result<&Session, &'static str> {
    let port = match seat {
        Ok(Seat::Port(port)) => port,
        Ok(Seat::Subagent) => return Err(SUBAGENT),
        Ok(Seat::Unknown) => return Err(NO_SEAT),
        Err(_) => return Err(NO_ANSWER),
    };
    let mut codex = sessions.iter().filter(|s| s.agent == Some(Agent::Codex));
    codex.find(|s| listens(s.pid, port)).ok_or(NO_PANE)
}

pub(super) fn session_of<'a>(sessions: &'a [Session], caller: &Caller) -> Result<&'a Session, &'static str> {
    match origin(sessions, caller.pid, &procs::parent) {
        Origin::Agent(session) => Ok(session),
        Origin::Unknown => Err(NOT_AN_AGENT),
        Origin::CodexServer => {
            let thread = caller.codex_thread.as_deref().ok_or(NO_THREAD)?;
            let session = by_seat(sessions, codex_server::seat(&codex_home(), thread), procs::listens_on)?;
            remember(session, thread);
            Ok(session)
        }
    }
}

/// The thread in which each Codex last ran a command of ours, by process.
static SPOKE: Mutex<Option<HashMap<(i32, u64), String>>> = Mutex::new(None);

fn remember(s: &Session, thread: &str) {
    let Some(started) = s.started else { return };
    let mut spoke = lock(&SPOKE);
    let spoke = spoke.get_or_insert_default();
    if spoke.len() >= 256 {
        spoke.clear();
    }
    spoke.insert((s.pid, started), thread.into());
}

pub(super) fn last_spoke_in(s: &Session) -> Option<String> {
    let key = (s.pid, s.started?);
    lock(&SPOKE).as_ref()?.get(&key).cloned()
}

fn opened(pid: i32, thread: &str) -> bool {
    let is_rollout = |path: &std::path::Path| {
        let name = path.file_stem().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("rollout-") && name.ends_with(thread))
    };
    // One that runs without the shared server writes the thread itself.
    !procs::open_files_matching(pid, is_rollout).is_empty()
        || matches!(codex_server::seat(&codex_home(), thread), Ok(Seat::Port(port)) if procs::listens_on(pid, port))
}

/// What was found out of a process and a thread: it did open it, or did not when last asked.
#[derive(Default)]
struct Findings(HashMap<(i32, u64, String), Option<Instant>>);

impl Findings {
    fn of(&self, key: &(i32, u64, String), now: Instant) -> Option<bool> {
        match self.0.get(key)? {
            None => Some(true),
            Some(asked) => (now.saturating_duration_since(*asked) < ASK_AGAIN).then_some(false),
        }
    }

    fn note(&mut self, key: (i32, u64, String), sure: bool, now: Instant) {
        if self.0.len() >= 256 {
            self.0.clear();
        }
        self.0.insert(key, (!sure).then_some(now));
    }
}

/// Whether this Codex certainly opened the thread. That it did stays true, and is asked once.
pub(super) fn has_opened(s: &Session, thread: &str) -> bool {
    static KNOWN: Mutex<Option<Findings>> = Mutex::new(None);
    let Some(started) = s.started else { return false };
    let key = (s.pid, started, thread.to_string());
    let known = lock(&KNOWN).as_ref().and_then(|known| known.of(&key, Instant::now()));
    known.unwrap_or_else(|| {
        let sure = opened(s.pid, thread);
        lock(&KNOWN).get_or_insert_default().note(key, sure, Instant::now());
        sure
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_session;
    use super::*;

    fn codex(pane: &str, pid: i32) -> Session {
        let mut s = test_session(pane, Some(Agent::Codex), None, 0);
        s.pid = pid;
        s
    }

    #[test]
    fn the_nearest_agent_above_a_command_started_it() {
        let mut claude = test_session("%0", Some(Agent::Claude), None, 0);
        claude.pid = 900_010;
        let sessions = [claude, codex("%1", 900_020)];
        // The command, its shell, Claude Code; and another shell that no agent started.
        let parent = |pid| match pid {
            900_012 => Some(900_011),
            900_011 => Some(900_010),
            900_010 | 900_031 => Some(1),
            _ => None,
        };
        let from = |pid| match origin(&sessions, pid, &parent) {
            Origin::Agent(s) => Some(s.pane.id.as_str()),
            _ => None,
        };
        assert_eq!(from(900_012), Some("%0"));
        assert_eq!(from(900_031), None);
    }

    #[test]
    fn terminals_that_share_a_codex_server_are_told_apart_by_the_port_they_listen_on() {
        // Another program with the port of a closed terminal is no Codex in a pane.
        let mut other = codex("%0", 10);
        other.agent = Some(Agent::Claude);
        let sessions = [other, codex("%1", 11), codex("%2", 12)];
        let listens = |pid, port| matches!((pid, port), (10, 4000) | (11, 4001) | (12, 4002));
        let from = |seat| by_seat(&sessions, seat, listens).map(|s| s.pane.id.as_str());
        assert_eq!(from(Ok(Seat::Port(4001))), Ok("%1"));
        assert_eq!(from(Ok(Seat::Port(4002))), Ok("%2"));
        assert_eq!(from(Ok(Seat::Port(4000))), Err(NO_PANE));
        assert_eq!(from(Ok(Seat::Subagent)), Err(SUBAGENT));
        assert_eq!(from(Ok(Seat::Unknown)), Err(NO_SEAT));
        assert_eq!(from(Err(io::Error::other("silent"))), Err(NO_ANSWER));
    }

    #[test]
    fn the_thread_of_the_last_command_is_kept_for_that_process_only() {
        let mut s = codex("%1", 900_100);
        s.started = Some(1);
        assert_eq!(last_spoke_in(&s), None);
        remember(&s, "one");
        remember(&s, "two");
        assert_eq!(last_spoke_in(&s).as_deref(), Some("two"));
        s.started = Some(2);
        assert_eq!(last_spoke_in(&s), None, "another process with the same pid");
    }

    #[test]
    fn a_codex_that_did_not_open_a_thread_is_asked_again_only_after_a_while() {
        let (mut findings, start) = (Findings::default(), Instant::now());
        let (yes, no) = ((1, 1, "a".to_string()), (2, 1, "a".to_string()));
        assert_eq!(findings.of(&yes, start), None);
        findings.note(yes.clone(), true, start);
        findings.note(no.clone(), false, start);
        assert_eq!(
            (findings.of(&yes, start), findings.of(&no, start)),
            (Some(true), Some(false))
        );
        let later = start + ASK_AGAIN;
        assert_eq!((findings.of(&yes, later), findings.of(&no, later)), (Some(true), None));
    }

    #[test]
    fn a_codex_without_the_shared_server_holds_its_thread_open_itself() {
        let thread = "01a2b503-6820-7f40-8291-f0a758ea68a0";
        let path = crate::state_file(&format!("rollout-2026-12-27T10-00-29-{thread}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        let mut me = codex("%1", std::process::id() as i32);
        me.started = Some(1);
        assert!(!has_opened(&me, "01a2b503-687a-7620-a37f-5fc12ac7d576"));
        assert!(has_opened(&me, thread));
        drop(file);
        std::fs::remove_file(path).unwrap();
        assert!(has_opened(&me, thread), "known from before");
        me.pid = i32::MAX;
        assert!(!has_opened(&me, thread));
    }
}
