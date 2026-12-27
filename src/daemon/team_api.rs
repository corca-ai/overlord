//! What agents ask of the daemon through `overlord list`, `send` and `wait` (`/api/team`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, header, json_resp, query, with_mutation};
use super::scan::Session;
use super::team_caller::{self, Caller};
use super::team_link::{Ask, Reply};
use crate::fs_util::lock;
use crate::procs::Agent;
use crate::push_http::HttpClient;
use crate::team::{Live, MAX_TEXT, Outcome, Owner, Receipt, Waiter};

/// How long another host may take to tell who works there.
const LIST_PATIENCE_MS: i64 = 5_000;
const CONNECT_PATIENCE_MS: i64 = 4_000;
const SEND_PATIENCE_MS: i64 = 10_000;
/// A message whose every byte JSON has escaped, and the names around it.
const MAX_BODY: usize = 6 * MAX_TEXT + 1024;

#[derive(Deserialize)]
struct SendReq {
    caller: Caller,
    to: String,
    text: String,
}

/// What one daemon asks another to keep for an agent of its own.
#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Letter {
    from: String,
    /// The name alone: the host is the one that is asked.
    to: String,
    text: String,
}

impl Letter {
    pub(super) fn is_from(&self, host: &str) -> bool {
        let sender = self.from.split_once('@');
        sender.is_some_and(|(name, from)| crate::team::is_name(name) && from == host)
    }
}

/// An answer as a status and JSON, whichever way it travels.
#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Said(pub u16, pub Value);

impl Said {
    pub(super) fn refusal(status: u16, reason: &str) -> Self {
        Self(status, json!({ "error": reason }))
    }

    fn response(&self) -> Resp {
        json_resp(self.0, &self.1)
    }
}

#[derive(Deserialize)]
struct WaitReq {
    caller: Caller,
    /// For ever, if none.
    timeout_ms: Option<u64>,
}

/// Only an agent whose sessions are told apart exactly can be written to.
fn has_address(s: &Session) -> bool {
    s.agent.is_some() && s.label.name.is_some()
}

fn state_word(s: &Session) -> &'static str {
    s.state.as_ref().map_or("unknown", |state| state.kind)
}

fn member(s: &Session) -> Value {
    json!({
        "pane": s.pane.id,
        "agent": s.agent.map(Agent::as_str),
        "name": s.label.name.as_deref().filter(|_| has_address(s)),
        "duplicate": s.label.duplicate,
        "problem": s.label.problem,
        "project": s.label.project,
        "state": state_word(s),
    })
}

pub(super) fn owner(s: &Session) -> Option<Owner> {
    let started = s.agent.and(s.started)?;
    Some(Owner { pid: s.pid, started })
}

/// Whether anybody will want to resume it. `/clear` is the first entry of the conversation that
/// it starts, and until an answer comes no command shows that there is more.
fn was_used(s: &Session) -> bool {
    let is_command = |request: &str| request.starts_with(['/', '!']);
    s.latest_response.is_some() || s.latest_request.as_deref().is_some_and(|r| !is_command(r))
}

/// The conversation an agent is certainly in, if anything was said there. Some states are
/// guesses; of Codex it is found out whether the thread was opened there. Where nothing even
/// suggests a thread, the one in which it last ran a command of ours is known.
fn conversation(s: &Session) -> Option<String> {
    seen_conversation(s).or_else(|| team_caller::last_spoke_in(s))
}

fn seen_conversation(s: &Session) -> Option<String> {
    let state = s.state.as_ref()?;
    let id = state.session_id.as_deref()?;
    let certain = || match s.agent {
        Some(Agent::Codex) => team_caller::has_opened(s, id),
        _ => !state.approx,
    };
    (was_used(s) && certain()).then(|| id.to_string())
}

fn live(s: &Session) -> Option<Live> {
    Some(Live {
        owner: owner(s)?,
        agent: s.agent?.as_str().into(),
        conversation: conversation(s),
        name: s.label.name.clone(),
        project: s.label.project.clone(),
    })
}

fn patience(ms: i64) -> Duration {
    Duration::from_millis(ms.unsigned_abs())
}

/// What a host said of itself, if it knows its agents.
fn report(answer: Value) -> Option<Value> {
    answer["agents"].is_array().then_some(answer)
}

fn report_at(url: &str) -> Option<Value> {
    let body = HttpClient::new()?.get(&format!("{url}/api/team"), LIST_PATIENCE_MS)?;
    report(serde_json::from_slice(&body).ok()?)
}

/// Whether the message was kept is not known: it must not be sent again unasked.
fn unconfirmed(host: &str) -> Said {
    let reason = format!("{host} did not confirm it; the message may have been saved");
    Said(502, json!({ "error": reason, "unconfirmed": true }))
}

fn send_to(host: &str, url: &str, letter: &Letter) -> Said {
    let (Some(mut http), Ok(body)) = (HttpClient::new(), serde_json::to_vec(letter)) else {
        return Said::refusal(500, "the message could not be sent");
    };
    http.connect_within(CONNECT_PATIENCE_MS);
    let headers = ["Content-Type: application/json", "X-Overlord: 1"];
    let answer = http.post(&format!("{url}/api/team/deliver"), &headers, &body, SEND_PATIENCE_MS);
    let (status, text) = match answer {
        Ok(answer) => answer,
        Err(_) if http.was_sent() => return unconfirmed(host),
        Err(e) => return Said::refusal(503, &format!("{host} cannot be reached: {e}")),
    };
    judge(host, Said(status, serde_json::from_str(&text).unwrap_or_default()))
}

/// What another host's answer to a message comes to.
fn judge(host: &str, said: Said) -> Said {
    let Said(status, answer) = said;
    match (status, answer["error"].as_str()) {
        (200, _) if answer["saved"] == true => Said(200, answer),
        // A proxy in between speaks in other words than the daemon.
        (404, Some("not found")) => Said::refusal(409, &format!("Overlord on {host} is too old to take messages")),
        (400..=499 | 503, Some(reason)) => Said::refusal(status, reason),
        _ => unconfirmed(host),
    }
}

/// These speak for the agent that runs them, so they are taken from this host only.
fn refuse_remote(req: &Request) -> Option<Resp> {
    let remote = header(req, "X-Forwarded-For").is_some() || header(req, "Origin").is_some();
    remote.then(|| err(403, "only for commands on this host"))
}

fn answer_wait(req: Request, outcome: Outcome) {
    let _ = req.respond(match outcome {
        Outcome::Messages(text, receipt) => json_resp(200, &json!({ "text": text, "receipt": receipt })),
        Outcome::TimedOut => json_resp(200, &json!({ "timed_out": true })),
    });
}

impl Http {
    /// Tells the inboxes who is there.
    pub(super) fn follow_agents(&self, sessions: &[Session]) {
        if self.inboxes.is_empty() {
            return;
        }
        let lives: Vec<Live> = sessions.iter().filter_map(live).collect();
        self.inboxes.reconcile(&lives);
    }

    pub(super) fn with_inbox(&self, s: &Session, mut json: Value) -> Value {
        let (unread, waiting) = owner(s).map_or((0, false), |owner| self.inboxes.badge(owner));
        json["unread"] = unread.into();
        json["waiting"] = waiting.into();
        json
    }

    /// The sessions as they are at this moment, or nothing if tmux does not say.
    fn sessions_now(&self) -> Result<Arc<Vec<Session>>, Said> {
        self.invalidate_scan();
        let sessions = self.cached_scan();
        if self.scan_is_outdated() {
            return Err(Said::refusal(503, crate::tmux::NO_ANSWER));
        }
        self.follow_agents(&sessions);
        Ok(sessions)
    }

    /// The agent that runs a command. The command may be the first to tell which conversation
    /// that agent is in, and with it whose messages it inherits.
    fn speaker<'a>(&self, sessions: &'a [Session], caller: &Caller) -> Result<&'a Session, Resp> {
        let session = team_caller::session_of(sessions, caller).map_err(|reason| err(409, reason))?;
        if caller.codex_thread.is_some() {
            self.follow_agents(sessions);
        }
        Ok(session)
    }

    pub(super) fn local_members(&self) -> Option<Vec<Value>> {
        let sessions = self.cached_scan();
        let known = !self.scan_is_outdated();
        known.then(|| sessions.iter().filter(|s| s.has_agent()).map(member).collect())
    }

    /// The agents of this host, what is free of it, and the accounts it is logged in to.
    pub(super) fn own_report(&self) -> Option<Value> {
        crate::quota::touch();
        let agents = self.local_members()?;
        let accounts = lock(&self.quotas)["accounts"].clone();
        let capacity = crate::metrics::capacity();
        Some(json!({ "host": self.cfg.name, "agents": agents, "capacity": capacity, "accounts": accounts }))
    }

    /// The same of another host, or nothing if it cannot be asked.
    fn report_of(&self, host: &str, url: &str) -> Option<Value> {
        if !self.cfg.is_called_by(host) {
            return report_at(url);
        }
        match self.links.ask(host, Ask::List, patience(LIST_PATIENCE_MS)) {
            Reply::Said(Said(200, answer)) => report(answer),
            _ => None,
        }
    }

    fn pass_on(&self, host: &str, url: &str, letter: Letter) -> Said {
        if !self.cfg.is_called_by(host) {
            return send_to(host, url, &letter);
        }
        match self.links.ask(host, Ask::Deliver(letter), patience(SEND_PATIENCE_MS)) {
            Reply::Said(said) => judge(host, said),
            Reply::Lost => unconfirmed(host),
            Reply::NotAsked => {
                let reason = format!("{host} keeps no line open to this host, which cannot dial it");
                Said::refusal(503, &reason)
            }
        }
    }

    /// What every configured host says of itself, or `null` for its agents where it did not
    /// answer. The others are asked at the same time, and each for itself only.
    fn all_reports(&self) -> Vec<Value> {
        let others: Vec<_> = self.cfg.others().collect();
        let answers: Vec<_> = std::thread::scope(|scope| {
            let asked: Vec<_> = others
                .iter()
                .map(|(host, url)| std::thread::Builder::new().spawn_scoped(scope, || self.report_of(host, url)))
                .collect();
            let own = self.own_report();
            let answers = asked.into_iter().map(|t| t.ok().and_then(|t| t.join().ok()).flatten());
            std::iter::once(own).chain(answers).collect()
        });
        let names = std::iter::once(&self.cfg.name).chain(others.iter().map(|(name, _)| name));
        names
            .zip(answers)
            .map(|(host, report)| {
                let mut report = report.unwrap_or_else(|| json!({ "agents": null }));
                // By the name that is used here.
                report["host"] = host.as_str().into();
                report
            })
            .collect()
    }

    pub(super) fn api_team(&self, url: &str) -> Resp {
        if query(url).contains_key("all") {
            return json_resp(200, &json!({ "hosts": self.all_reports() }));
        }
        match self.own_report() {
            Some(report) => json_resp(200, &report),
            None => err(503, crate::tmux::NO_ANSWER),
        }
    }

    /// Who the caller is, for the help it reads.
    pub(super) fn api_team_me(&self, req: &Request, url: &str) -> Resp {
        if let Some(refusal) = refuse_remote(req) {
            return refusal;
        }
        let q = query(url);
        let caller = Caller {
            pid: q.get("pid").and_then(|v| v.parse().ok()).unwrap_or(0),
            codex_thread: q.get("codex_thread").cloned(),
        };
        let sessions = self.cached_scan();
        match team_caller::session_of(&sessions, &caller) {
            Ok(s) => json_resp(200, &json!({ "host": self.cfg.name, "me": member(s) })),
            Err(reason) => json_resp(200, &json!({ "reason": reason })),
        }
    }

    fn letter(&self, sent: SendReq) -> Result<(String, Letter), Resp> {
        let sessions = self.sessions_now().map_err(|said| said.response())?;
        let session = self.speaker(&sessions, &sent.caller)?;
        let pane = &session.pane.id;
        let name = match (&session.label.name, session.label.duplicate) {
            (Some(name), false) => name,
            (Some(name), true) => {
                return Err(err(
                    409,
                    &format!("another pane here is called {name} too; rename one of them"),
                ));
            }
            (None, _) => {
                let how = format!("you have no name yet: tmux set -p -t {pane} @overlord_name NAME");
                return Err(err(409, &how));
            }
        };
        let Some((to, host)) = sent.to.split_once('@') else {
            return Err(err(400, "a full address is needed, such as engine@m4"));
        };
        let letter = Letter {
            from: format!("{name}@{}", self.cfg.name),
            to: to.into(),
            text: sent.text,
        };
        Ok((host.into(), letter))
    }

    pub(super) fn api_team_send(&self, req: &mut Request) -> Resp {
        if let Some(refusal) = refuse_remote(req) {
            return refusal;
        }
        with_mutation(req, MAX_BODY, |sent: SendReq| {
            let (host, letter) = match self.letter(sent) {
                Ok(ready) => ready,
                Err(refusal) => return refusal,
            };
            if host == self.cfg.name {
                return self.deliver(&letter).response();
            }
            match self.cfg.others().find(|(name, _)| *name == host) {
                Some((_, url)) => self.pass_on(&host, url, letter).response(),
                None => err(404, &format!("no host is called {host} here")),
            }
        })
    }

    pub(super) fn deliver(&self, letter: &Letter) -> Said {
        let sessions = match self.sessions_now() {
            Ok(sessions) => sessions,
            Err(refusal) => return refusal,
        };
        let address = format!("{}@{}", letter.to, self.cfg.name);
        let mut called = sessions.iter().filter(|s| s.label.name.as_ref() == Some(&letter.to));
        let Some(session) = called.next() else {
            return Said::refusal(404, &format!("nobody is called {address}"));
        };
        if session.label.duplicate {
            return Said::refusal(409, &format!("more than one pane is called {address}"));
        }
        let Some(live) = live(session) else {
            return Said::refusal(
                409,
                &format!("no agent that takes messages runs in the pane of {address}"),
            );
        };
        match self.inboxes.deliver(&live, &letter.from, &letter.text) {
            Ok(waited) => Said(
                200,
                json!({ "saved": true, "waiting": waited, "state": state_word(session) }),
            ),
            Err(reason) => Said::refusal(409, &reason),
        }
    }

    pub(super) fn api_team_deliver(&self, req: &mut Request) -> Resp {
        with_mutation(req, MAX_BODY, |letter: Letter| {
            let is_address = letter.from.split_once('@').is_some_and(|(name, host)| {
                crate::team::is_name(name) && !host.is_empty() && !host.contains(char::is_whitespace)
            });
            if !is_address || letter.from.len() > 128 {
                return err(400, "bad sender");
            }
            self.deliver(&letter).response()
        })
    }

    pub(super) fn api_team_printed(&self, req: &mut Request) -> Resp {
        if let Some(refusal) = refuse_remote(req) {
            return refusal;
        }
        with_mutation(req, 1024, |receipt: Receipt| {
            json_resp(200, &json!({ "ok": self.inboxes.printed(&receipt) }))
        })
    }

    fn waiting_agent(&self, req: &mut Request) -> Result<(Owner, WaitReq), Resp> {
        if let Some(refusal) = refuse_remote(req) {
            return Err(refusal);
        }
        let body = super::http_util::mutation_body(req, 4096)?;
        let asked: WaitReq = serde_json::from_slice(&body).map_err(|_| err(400, "bad json"))?;
        let sessions = self.sessions_now().map_err(|said| said.response())?;
        let session = self.speaker(&sessions, &asked.caller)?;
        if session.label.duplicate {
            return Err(err(409, "another pane here has the same name; rename one of them"));
        }
        let owner = owner(session).ok_or_else(|| err(409, "this agent has just ended"))?;
        Ok((owner, asked))
    }

    fn waiter(&self, req: &mut Request) -> Result<(Owner, Owner, Option<Instant>), Resp> {
        let (owner, asked) = self.waiting_agent(req)?;
        let pid = asked.caller.pid;
        let info = crate::procs::bsd_info(pid).ok_or_else(|| err(409, "the waiting command has ended"))?;
        let started = info.start_secs;
        // Far more than a century is no time at all.
        let wait = asked.timeout_ms.map(|ms| Duration::from_millis(ms.min(1 << 42)));
        Ok((owner, Owner { pid, started }, wait.map(|wait| Instant::now() + wait)))
    }

    /// The request is kept, without a thread, until there is something to say.
    pub(super) fn start_wait(&self, mut req: Request) {
        let (owner, command, until) = match self.waiter(&mut req) {
            Ok(ready) => ready,
            Err(refusal) => {
                let _ = req.respond(refusal);
                return;
            }
        };
        let place = Arc::new(Mutex::new(Some(req)));
        let kept = Arc::clone(&place);
        let reply = move |outcome| {
            if let Some(req) = lock(&kept).take() {
                answer_wait(req, outcome);
            }
        };
        let waiter = Waiter {
            owner,
            command,
            until,
            reply: Box::new(reply),
        };
        if let Err(reason) = self.inboxes.wait(waiter)
            && let Some(req) = lock(&place).take()
        {
            let _ = req.respond(err(409, reason));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::test_session;
    use super::*;

    #[test]
    fn only_a_clear_answer_tells_what_became_of_a_message() {
        let judged = |status, answer: Value| {
            let Said(status, answer) = judge("m2", Said(status, answer));
            (status, answer["unconfirmed"] == true)
        };
        assert_eq!(judged(200, json!({ "saved": true })), (200, false));
        assert_eq!(judged(409, json!({ "error": "their inbox is full" })), (409, false));
        assert_eq!(
            judged(404, json!({ "error": "not found" })),
            (409, false),
            "an old daemon"
        );
        // A proxy that lost the daemon behind it, or something else altogether.
        for (status, answer) in [
            (200, Value::Null),
            (404, Value::Null),
            (502, json!({ "error": "bad gateway" })),
        ] {
            assert_eq!(judged(status, answer), (502, true));
        }
    }

    #[test]
    fn a_conversation_that_only_began_with_clear_has_nobody_to_resume_it() {
        let used = |request: Option<&str>, response: Option<&str>| {
            let mut s = test_session("%0", Some(Agent::Claude), Some("idle"), 0);
            (s.latest_request, s.latest_response) = (request.map(Into::into), response.map(Into::into));
            was_used(&s)
        };
        assert!(!used(None, None));
        assert!(!used(Some("/clear"), None));
        assert!(used(Some("fix it"), None));
        assert!(used(Some("/review"), Some("Looks good.")));
    }
}
