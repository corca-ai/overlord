//! Which agent a command was started by. A wrong guess would sign one agent's words with the
//! name of another, so there is an answer only where it is certain.

use super::scan::Session;
use crate::file_state::title_thread;
use crate::procs::{self, Agent};

const NOT_AN_AGENT: &str = "this command was not started by an agent in a tmux pane";
const NO_THREAD: &str = "no terminal title shows this Codex thread, so its pane is not certain: only the main agent \
of a pane can do this, and [tui] in ~/.codex/config.toml needs \
terminal_title = [\"run-state\", \"thread-name\", \"thread-id\"]";

const MAX_ANCESTORS: usize = 32;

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
    /// thread tells them apart. `TMUX_PANE` names the pane that happened to start the server.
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

/// The one pane whose title names the thread, whole or cut short by Codex.
fn by_thread<'a>(sessions: &'a [Session], thread: &str) -> Option<&'a Session> {
    let shows = |s: &&Session| title_thread(&s.pane.title).is_some_and(|shown| thread.starts_with(shown));
    let mut found = sessions.iter().filter(|s| s.agent == Some(Agent::Codex)).filter(shows);
    found.next().filter(|_| found.next().is_none())
}

fn resolve<'a>(
    origin: &Origin<'a>,
    sessions: &'a [Session],
    thread: Option<&str>,
) -> Result<&'a Session, &'static str> {
    match origin {
        Origin::Agent(session) => Ok(session),
        Origin::CodexServer => thread.and_then(|t| by_thread(sessions, t)).ok_or(NO_THREAD),
        Origin::Unknown => Err(NOT_AN_AGENT),
    }
}

pub(super) fn session_of<'a>(sessions: &'a [Session], caller: &Caller) -> Result<&'a Session, &'static str> {
    let from = origin(sessions, caller.pid, &procs::parent);
    resolve(&from, sessions, caller.codex_thread.as_deref())
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_session;
    use super::*;

    const ONE: &str = "01a2b503-6820-7f40-8291-f0a758ea68a0";
    const TWO: &str = "01a2b503-687a-7620-a37f-5fc12ac7d576";

    fn codex(pane: &str, pid: i32, title: &str) -> Session {
        let mut s = test_session(pane, Some(Agent::Codex), None, 0);
        (s.pid, s.pane.title) = (pid, title.into());
        s
    }

    #[test]
    fn the_nearest_agent_above_a_command_started_it() {
        let mut claude = test_session("%0", Some(Agent::Claude), None, 0);
        claude.pid = 900_010;
        let sessions = [claude, codex("%1", 900_020, "Ready")];
        // The command, its shell, Claude Code; and another shell that no agent started.
        let parent = |pid| match pid {
            900_012 => Some(900_011),
            900_011 => Some(900_010),
            900_010 | 900_031 => Some(1),
            _ => None,
        };
        let from = |pid| resolve(&origin(&sessions, pid, &parent), &sessions, Some(ONE)).map(|s| s.pane.id.as_str());
        assert_eq!(
            from(900_012),
            Ok("%0"),
            "a thread left in the environment does not matter"
        );
        assert_eq!(from(900_031), Err(NOT_AN_AGENT));
    }

    #[test]
    fn terminals_that_share_a_codex_server_are_told_apart_by_the_thread_in_their_title() {
        let cut = |id: &str| format!("Ready | Run it | {}...", &id[..29]);
        let mut sessions = vec![codex("%1", 11, &cut(ONE)), codex("%2", 12, &format!("Working | {TWO}"))];
        let from =
            |sessions: &[Session], thread| resolve(&Origin::CodexServer, sessions, thread).map(|s| s.pane.id.clone());
        assert_eq!(from(&sessions, Some(ONE)).as_deref(), Ok("%1"));
        assert_eq!(from(&sessions, Some(TWO)).as_deref(), Ok("%2"));
        assert_eq!(
            from(&sessions, Some("01a2b503-0000-7620-a37f-5fc12ac7d576")),
            Err(NO_THREAD)
        );
        assert_eq!(from(&sessions, None), Err(NO_THREAD));
        sessions.push(codex("%3", 13, &cut(ONE)));
        assert_eq!(from(&sessions, Some(ONE)), Err(NO_THREAD), "two show the same thread");
    }
}
