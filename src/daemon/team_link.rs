//! Hosts that cannot dial the others (`OVERLORD_REVERSE_LINKS`). Those they cannot dial each keep
//! a request open to them, which such a host answers with what it wants to know. Only two things
//! can be asked that way: who works there, and to take a message. Both sides must be told of it by
//! that setting, and no host passes on what it hears.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::Request;

use super::http_util::{Resp, err, header, json_resp, mutation_body, origin_of};
use super::team_api::{Letter, Said};
use super::{Config, Http};
use crate::fs_util::lock;
use crate::push_http::HttpClient;

/// A line is renewed this often. So one that broke unseen does not stay for long.
const RENEW: Duration = Duration::from_secs(120);
const RENEW_PATIENCE_MS: i64 = 150_000;
const CONNECT_PATIENCE_MS: i64 = 10_000;
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// A list of some hundred agents.
const MAX_ANSWER: usize = 256 * 1024;

/// The hosts that cannot dial, as every host is told in the same words.
pub fn one_way_hosts() -> Vec<String> {
    let told = std::env::var("OVERLORD_REVERSE_LINKS").unwrap_or_default();
    let names = told.split(|c: char| c.is_whitespace() || c == ',');
    names.filter(|name| !name.is_empty()).map(String::from).collect()
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Ask {
    List,
    Deliver(Letter),
}

#[derive(Deserialize, Serialize)]
struct Answer {
    id: u64,
    said: Said,
}

/// What the dialling host says when it opens the line.
#[derive(Deserialize, Serialize)]
struct Hello {
    host: String,
    answer: Option<Answer>,
}

pub(super) enum Reply {
    Said(Said),
    /// It never left this host.
    NotAsked,
    /// It left, and nothing came back.
    Lost,
}

#[derive(Default)]
struct Line {
    open: Option<(Request, Instant)>,
    queue: VecDeque<(u64, Ask)>,
    asked: HashMap<u64, Sender<Said>>,
}

impl Line {
    fn send_next(&mut self) {
        if !self.queue.is_empty()
            && let Some((req, _)) = self.open.take()
            && let Some((id, ask)) = self.queue.pop_front()
        {
            // If this fails nobody knows how much arrived: the one who asks is told so in time.
            let _ = req.respond(json_resp(200, &json!({ "id": id, "ask": ask })));
        }
    }
}

#[derive(Default)]
struct Lines {
    by_host: HashMap<String, Line>,
    last_id: u64,
}

#[derive(Default)]
pub(super) struct Links {
    lines: Mutex<Lines>,
    opened: Condvar,
}

impl Links {
    /// Asks a host over the line that it keeps open, or opens in time.
    pub(super) fn ask(&self, host: &str, ask: Ask, patience: Duration) -> Reply {
        let (tx, rx) = channel();
        let id = {
            let mut lines = lock(&self.lines);
            // An answer to a question from before a restart must not pass for one of these.
            lines.last_id = crate::now_ms().max(lines.last_id + 1);
            let id = lines.last_id;
            let line = lines.by_host.entry(host.into()).or_default();
            line.asked.insert(id, tx);
            line.queue.push_back((id, ask));
            line.send_next();
            id
        };
        if let Ok(said) = rx.recv_timeout(patience) {
            return Reply::Said(said);
        }
        let mut lines = lock(&self.lines);
        let line = lines.by_host.entry(host.into()).or_default();
        line.asked.remove(&id);
        let waiting = line.queue.len();
        line.queue.retain(|(queued, _)| *queued != id);
        if line.queue.len() < waiting {
            return Reply::NotAsked;
        }
        rx.try_recv().map_or(Reply::Lost, Reply::Said)
    }

    #[cfg(test)]
    pub(super) fn has_line(&self, host: &str) -> bool {
        lock(&self.lines)
            .by_host
            .get(host)
            .is_some_and(|line| line.open.is_some())
    }

    fn open(&self, hello: Hello, req: Request) {
        let mut lines = lock(&self.lines);
        let line = lines.by_host.entry(hello.host).or_default();
        if let Some(answer) = hello.answer
            && let Some(asker) = line.asked.remove(&answer.id)
        {
            let _ = asker.send(answer.said);
        }
        if let Some((old, _)) = line.open.replace((req, Instant::now())) {
            let _ = old.respond(json_resp(200, &json!({})));
        }
        line.send_next();
        self.opened.notify_one();
    }

    /// Lets go of the lines that were open for long enough; their hosts open them again.
    fn renew(&self) -> ! {
        let mut lines = lock(&self.lines);
        loop {
            for line in lines.by_host.values_mut() {
                if let Some((req, _)) = line.open.take_if(|(_, since)| since.elapsed() >= RENEW) {
                    let _ = req.respond(json_resp(200, &json!({})));
                }
            }
            let open = lines.by_host.values().filter_map(|line| line.open.as_ref());
            let next = open.map(|(_, since)| RENEW.saturating_sub(since.elapsed())).min();
            // With no line open there is nothing to renew until one is.
            let pause = next.unwrap_or(Duration::from_secs(3600));
            lines = match self.opened.wait_timeout(lines, pause) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }
}

impl Config {
    fn is_one_way(&self, host: &str) -> bool {
        self.one_way.iter().any(|name| name == host)
    }

    /// Whether this host can only answer the calls of that one.
    pub(super) fn is_called_by(&self, host: &str) -> bool {
        self.is_one_way(&self.name) && !self.is_one_way(host)
    }
}

fn addresses(url: &str) -> Vec<IpAddr> {
    let place = origin_of(url).map(|(_, place)| place).unwrap_or_default();
    let with_port = if place.rsplit(':').next().is_some_and(|p| p.parse::<u16>().is_ok()) {
        place
    } else {
        format!("{place}:443")
    };
    with_port
        .to_socket_addrs()
        .map(|found| found.map(|a| a.ip()).collect())
        .unwrap_or_default()
}

/// Where a request began. The proxy sets the header itself; without it, it began on this machine.
fn source(req: &Request) -> Option<IpAddr> {
    match header(req, "X-Forwarded-For") {
        Some(forwarded) => forwarded.rsplit(',').next()?.trim().parse().ok(),
        None => Some(req.remote_addr().map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |a| a.ip())),
    }
}

impl Http {
    fn greet(&self, req: &mut Request) -> Result<Hello, Resp> {
        let body = mutation_body(req, MAX_ANSWER)?;
        let hello: Hello = serde_json::from_slice(&body).map_err(|_| err(400, "bad json"))?;
        let caller = self.cfg.others().find(|(name, _)| *name == hello.host);
        let Some((_, url)) = caller.filter(|_| self.cfg.is_called_by(&hello.host)) else {
            return Err(err(403, "this host takes no line from that one"));
        };
        // Whoever holds the line hears what agents here write, and answers in that host's name.
        if !source(req).is_some_and(|ip| addresses(url).contains(&ip)) {
            return Err(err(403, "the line does not come from the host it names"));
        }
        Ok(hello)
    }

    /// The request is kept, without a thread, until this host has something to ask.
    pub(super) fn take_line(&self, mut req: Request) {
        match self.greet(&mut req) {
            Ok(hello) => self.links.open(hello, req),
            Err(refusal) => {
                let _ = req.respond(refusal);
            }
        }
    }

    /// Does what the one at the other end asks, for nobody but itself.
    fn obey(&self, host: &str, ask: Ask) -> Said {
        match ask {
            Ask::List => match self.own_report() {
                Some(report) => Said(200, report),
                None => Said::refusal(503, crate::tmux::NO_ANSWER),
            },
            Ask::Deliver(letter) if letter.is_from(host) => self.deliver(&letter),
            Ask::Deliver(_) => Said::refusal(400, "bad sender"),
        }
    }

    /// Opens the line once, and gives what was asked through it, if anything was.
    fn call(&self, url: &str, answer: Option<Answer>) -> Option<Option<(u64, Ask)>> {
        #[derive(Deserialize)]
        struct Asked {
            id: Option<u64>,
            ask: Option<Ask>,
        }
        let hello = Hello {
            host: self.cfg.name.clone(),
            answer,
        };
        let body = serde_json::to_vec(&hello).ok()?;
        let mut http = HttpClient::new()?;
        http.connect_within(CONNECT_PATIENCE_MS);
        let headers = ["Content-Type: application/json", "X-Overlord: 1"];
        let answer = http.post(&format!("{url}/api/team/link"), &headers, &body, RENEW_PATIENCE_MS);
        let (_, text) = answer.ok().filter(|(status, _)| *status == 200)?;
        let asked: Asked = serde_json::from_str(&text).ok()?;
        Some(asked.id.zip(asked.ask))
    }

    fn keep_line(&self, host: &str, url: &str) -> ! {
        let mut pause = Duration::from_secs(1);
        let mut answer = None;
        loop {
            let began = Instant::now();
            match self.call(url, answer.take()) {
                Some(Some((id, ask))) => {
                    let said = self.obey(host, ask);
                    answer = Some(Answer { id, said });
                    pause = Duration::from_secs(1);
                    continue;
                }
                // It was let go in its time. Sooner means that another daemon has this name.
                Some(None) if began.elapsed() > Duration::from_secs(1) => {
                    pause = Duration::from_secs(1);
                    continue;
                }
                _ => std::thread::sleep(pause),
            }
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }
}

pub(super) fn start(http: &Arc<Http>) {
    let spawn = |name: &str, run: Box<dyn FnOnce() + Send>| {
        if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(run) {
            eprintln!("overlord: {name}: {e}");
        }
    };
    if http.cfg.is_one_way(&http.cfg.name) {
        let http = Arc::clone(http);
        spawn("links", Box::new(move || http.links.renew()));
        return;
    }
    for (host, url) in http.cfg.others().filter(|(name, _)| http.cfg.is_one_way(name)) {
        let (http, host, url) = (Arc::clone(http), host.clone(), url.clone());
        spawn("link", Box::new(move || http.keep_line(&host, &url)));
    }
}
