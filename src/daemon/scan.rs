//! Pane scanning, git branch detection, and session JSON serialization.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::http_util::{Resp, err, json_resp, query};
use super::seen::stop_fingerprint;
use super::{Http, States};
use crate::file_state::{Watched, story};
use crate::fs_util::{lock, write_atomic};
use crate::{live, procs, tmux};

#[derive(Default)]
pub(super) struct ScanCache {
    version: u64,
    /// When the sessions were found, unless something has changed since.
    at: Option<Instant>,
    sessions: Arc<Vec<Session>>,
    /// They are from before tmux stopped to answer.
    outdated: bool,
}

fn git_branch(dir: &str) -> Option<String> {
    let mut p = std::path::PathBuf::from(dir);
    loop {
        let dotgit = p.join(".git");
        if dotgit.is_dir() {
            return read_head(&dotgit);
        }
        if dotgit.is_file() {
            let s = std::fs::read_to_string(&dotgit).ok()?;
            let gitdir = s.strip_prefix("gitdir:")?.trim();
            return read_head(&p.join(gitdir));
        }
        if !p.pop() {
            return None;
        }
    }
}

fn read_head(gitdir: &std::path::Path) -> Option<String> {
    let s = std::fs::read_to_string(gitdir.join("HEAD")).ok()?;
    let s = s.trim();
    Some(match s.strip_prefix("ref: refs/heads/") {
        Some(b) => b.to_string(),
        None => s.chars().take(8).collect(),
    })
}

pub(super) struct Session {
    pub(super) pane: tmux::Pane,
    pub(super) pid: i32,
    pub(super) agent: Option<procs::Agent>,
    pub(super) ext_agent: Option<String>,
    pub(super) cwd: String,
    pub(super) branch: Option<String>,
    pub(super) started: Option<u64>,
    /// The agent prints elsewhere than to its terminal.
    pub(super) headless: bool,
    /// Read-only state derived from the live agent’s own files.
    pub(super) state: Option<crate::file_state::State>,
    pub(super) latest_request: Option<String>,
    pub(super) latest_response: Option<String>,
    pub(super) activity: Option<String>,
    pub(super) task: Option<crate::file_state::Task>,
    pub(super) pending_questions: usize,
    pub(super) recent_links: Vec<crate::file_state::RecentLink>,
    pub(super) transcript: Option<std::path::PathBuf>,
    pub(super) bell: u64,
    pub(super) label: crate::team::Label,
}

impl Session {
    pub(super) fn has_agent(&self) -> bool {
        self.agent.is_some() || self.ext_agent.is_some()
    }
}

struct BuiltinAgentFlags {
    claude: bool,
    codex: bool,
    agy: bool,
    pi: bool,
}

impl BuiltinAgentFlags {
    fn snapshot() -> Self {
        Self {
            claude: crate::ext::is_enabled("claude"),
            codex: crate::ext::is_enabled("codex"),
            agy: crate::ext::is_enabled("agy"),
            pi: crate::ext::is_enabled("pi"),
        }
    }

    fn allows(&self, agent: procs::Agent) -> bool {
        match agent {
            procs::Agent::Claude => self.claude,
            procs::Agent::Codex => self.codex,
            procs::Agent::Agy => self.agy,
            procs::Agent::Pi => self.pi,
        }
    }
}

fn build_session(pane: tmux::Pane, enabled: &BuiltinAgentFlags) -> Session {
    let found = procs::find_agent(pane.pid, 3).filter(|(_, a)| enabled.allows(*a));
    let pid = found.map_or(pane.pid, |(pid, _)| pid);
    let agent = found.map(|(_, agent)| agent);
    let cwd = procs::cwd(pid).unwrap_or_else(|| pane.path.clone());
    let started = procs::bsd_info(pid).map(|i| i.start_secs);
    Session {
        pane,
        pid,
        agent,
        ext_agent: None,
        cwd,
        branch: None,
        started,
        headless: agent.is_some() && procs::is_headless(pid),
        state: None,
        latest_request: None,
        latest_response: None,
        activity: None,
        task: None,
        pending_questions: 0,
        recent_links: Vec::new(),
        transcript: None,
        bell: 0,
        label: crate::team::Label::default(),
    }
}

/// The bells of each pane. tmux counts them for a window, so they are a pane's only while it is
/// alone there: a bell of one pane must not make its neighbours look finished.
#[derive(Default)]
pub(super) struct Bells {
    /// The count at which each pane came to be alone, or nothing while it has neighbours. Its
    /// process is in the key: a tmux that is started again gives the same names anew.
    since: HashMap<String, Option<u64>>,
    /// As it is on the disk: started again, the daemon must not take old bells for new ones.
    kept: HashMap<String, Option<u64>>,
}

fn bell_key(pane: &tmux::Pane) -> String {
    format!("{}/{}", pane.id, pane.pid)
}

impl Bells {
    pub(super) fn load() -> Self {
        let kept: HashMap<_, _> = std::fs::read(crate::state_file("bells.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let since = kept.clone();
        Self { since, kept }
    }

    fn keep(&mut self) {
        // One that was always alone is counted from nothing anyway.
        let telling = self.since.iter().filter(|(_, since)| **since != Some(0));
        let now: HashMap<_, _> = telling.map(|(id, since)| (id.clone(), *since)).collect();
        if now == self.kept {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&now) {
            let _ = write_atomic(&crate::state_file("bells.json"), &bytes);
        }
        self.kept = now;
    }

    /// What rang before a pane was left alone may have been another one.
    fn count(&mut self, pane: &tmux::Pane, alone: bool) -> u64 {
        let key = bell_key(pane);
        let since = match self.since.get(&key) {
            _ if !alone => None,
            None => Some(0),
            Some(None) => Some(pane.bell),
            Some(Some(since)) => Some(*since.min(&pane.bell)),
        };
        self.since.insert(key, since);
        since.map_or(0, |since| pane.bell - since)
    }

    pub(super) fn assign(&mut self, sessions: &mut [Session]) {
        let mut panes: HashMap<(String, String), usize> = HashMap::new();
        let window = |s: &Session| (s.pane.session_id.clone(), s.pane.window.clone());
        for s in sessions.iter() {
            *panes.entry(window(s)).or_insert(0) += 1;
        }
        let known: HashSet<String> = sessions.iter().map(|s| bell_key(&s.pane)).collect();
        self.since.retain(|key, _| known.contains(key));
        for s in sessions {
            s.bell = self.count(&s.pane, panes.get(&window(s)) == Some(&1));
        }
        self.keep();
    }
}

fn populate_branches(sessions: &mut [Session]) {
    let mut cache: HashMap<String, Option<String>> = HashMap::new();
    for s in sessions {
        let branch = cache.entry(s.cwd.clone()).or_insert_with(|| git_branch(&s.cwd)).clone();
        s.branch = branch;
    }
}

fn apply_external_agents(sessions: &mut [Session]) {
    for s in sessions.iter_mut().filter(|s| s.agent.is_none()) {
        if let Some(ext) = crate::ext::agent::observe_external_agent(&s.pane.id, s.pid, &s.cwd) {
            s.ext_agent = Some(ext.agent_id);
            s.state = ext.obs.state;
            s.latest_request = ext.obs.latest_request;
            s.latest_response = ext.obs.latest_response;
            s.activity = ext.obs.activity;
            s.task = ext.obs.task;
            s.pending_questions = ext.obs.pending_questions;
            s.recent_links = crate::file_state::sanitize_links(&s.cwd, &ext.obs.recent_links);
        }
    }
}

fn label_sessions(sessions: &mut [Session]) {
    for s in sessions.iter_mut().filter(|s| s.pane.labelled) {
        s.label = crate::team::Label::of(&s.pane.id);
    }
}

/// Nothing if tmux does not answer.
pub(super) fn scan(states: &States, bells: &mut Bells) -> Option<Vec<Session>> {
    let enabled = BuiltinAgentFlags::snapshot();
    let mut sessions: Vec<Session> = tmux::panes()?.into_iter().map(|p| build_session(p, &enabled)).collect();
    bells.assign(&mut sessions);
    populate_branches(&mut sessions);
    let agents: Vec<_> = sessions
        .iter()
        .filter_map(|s| s.agent.map(|agent| (s.pid, agent, s.cwd.clone(), s.pane.title.clone())))
        .collect();
    let found = lock(states).scan(&agents);
    for (s, observed) in sessions.iter_mut().filter(|s| s.agent.is_some()).zip(found) {
        s.state = observed.state;
        s.latest_request = observed.latest_request;
        s.latest_response = observed.latest_response;
        s.activity = observed.activity;
        s.task = observed.task;
        s.pending_questions = observed.pending_questions;
        s.recent_links = crate::file_state::sanitize_links(&s.cwd, &observed.recent_links);
        s.transcript = observed.transcript;
    }
    apply_external_agents(&mut sessions);
    label_sessions(&mut sessions);
    Some(sessions)
}

/// A pane ID is authorized by membership in this host's tmux server, regardless
/// of whether it currently runs an agent, a shell or another terminal program.
pub(super) fn requested_panes(ids: &[&str]) -> Result<Vec<tmux::Pane>, Resp> {
    // Asked again, a tmux that is only slow may know the pane.
    let mut panes = tmux::panes().ok_or_else(|| err(503, tmux::NO_ANSWER))?;
    panes.retain(|pane| ids.contains(&pane.id.as_str()));
    if panes.len() == ids.len() {
        Ok(panes)
    } else {
        Err(err(404, "unknown pane"))
    }
}

pub(super) fn requested_pane(id: &str) -> Result<tmux::Pane, Resp> {
    requested_panes(&[id])?.pop().ok_or_else(|| err(404, "unknown pane"))
}

impl Http {
    pub(super) fn known_pane(&self, pane: &str) -> Result<(), Resp> {
        const PANE_TTL: Duration = Duration::from_secs(5);
        if !live::valid_id(pane, '%') {
            return Err(err(404, "unknown pane"));
        }
        let in_cache = {
            let cache = lock(&self.scan_cache);
            cache.at.is_some_and(|at| at.elapsed() < PANE_TTL) && cache.sessions.iter().any(|s| s.pane.id == pane)
        };
        if in_cache {
            Ok(())
        } else {
            requested_pane(pane).map(drop)
        }
    }

    pub(super) fn invalidate_scan(&self) {
        let mut cache = lock(&self.scan_cache);
        cache.version = cache.version.wrapping_add(1);
        cache.at = None;
    }

    /// The files behind the agents' states, as the last scan found them.
    pub(super) fn watched_files(&self) -> Vec<Watched> {
        let sessions = self.cached_scan();
        let agents = sessions.iter().filter_map(|s| Some((s.pid, s.agent?)));
        lock(&self.states).watched(agents)
    }

    #[cfg(test)]
    pub(super) fn found_for_tests(&self, transcript: std::path::PathBuf) {
        let mut session = super::tests::test_session("%0", Some(procs::Agent::Codex), None, 0);
        session.transcript = Some(transcript);
        lock(&self.scan_cache).sessions = Arc::new(vec![session]);
    }

    /// Where the agent of a pane writes what it does. Whoever asks follows the sessions as well,
    /// so the last scan will do, whatever its age.
    fn transcript_of(&self, pane: &str) -> Option<std::path::PathBuf> {
        let of = |sessions: &[Session]| sessions.iter().find(|s| s.pane.id == pane)?.transcript.clone();
        let known = of(&lock(&self.scan_cache).sessions);
        known.or_else(|| of(&self.cached_scan()))
    }

    /// What the agent of a pane said and did: the last of it, or what comes before or after a
    /// place in it.
    pub(super) fn api_log(&self, url: &str) -> Resp {
        let q = query(url);
        let place = |name| q.get(name).and_then(|at| at.parse().ok());
        let from = match (place("after"), place("before")) {
            (Some(at), _) => story::From::After(at),
            (_, Some(at)) => story::From::Before(at),
            _ => story::From::End,
        };
        let Some(path) = q.get("pane").and_then(|pane| self.transcript_of(pane)) else {
            return err(404, "no log");
        };
        match story::read(&path, q.get("log").map_or("", String::as_str), from) {
            Ok(page) => json_resp(200, &json!(page)),
            Err(_) => err(404, "no log"),
        }
    }

    fn fresh_cached_scan(&self, ttl: Duration) -> Result<Arc<Vec<Session>>, u64> {
        let cache = lock(&self.scan_cache);
        if cache.at.is_some_and(|at| at.elapsed() < ttl) {
            return Ok(Arc::clone(&cache.sessions));
        }
        Err(cache.version)
    }

    /// Whether tmux last gave no answer, and the sessions are those from before.
    pub(super) fn scan_is_outdated(&self) -> bool {
        lock(&self.scan_cache).outdated
    }

    /// The sessions. While tmux does not answer they stay as they were: an empty list would tell
    /// that every terminal has ended.
    pub(super) fn cached_scan(&self) -> Arc<Vec<Session>> {
        const TTL: Duration = Duration::from_millis(800);
        if let Ok(cached) = self.fresh_cached_scan(TTL) {
            return cached;
        }
        let mut bells = lock(&self.scan_flight);
        let version = match self.fresh_cached_scan(TTL) {
            Ok(cached) => return cached,
            Err(v) => v,
        };
        let found = scan(&self.states, &mut bells);
        let mut cache = lock(&self.scan_cache);
        cache.outdated = found.is_none();
        let fresh = found.map_or_else(|| Arc::clone(&cache.sessions), Arc::new);
        cache.sessions = Arc::clone(&fresh);
        if cache.version == version {
            cache.version = cache.version.wrapping_add(1);
            cache.at = Some(Instant::now());
        }
        fresh
    }
}

fn insert_state_fields(
    obj: &mut Map<String, Value>,
    s: &Session,
    seen: &HashMap<String, String>,
    settling: &HashSet<String>,
) {
    let st = s.state.as_ref();
    let approx = st.is_some_and(|x| x.approx);
    let unseen =
        !settling.contains(&s.pane.id) && stop_fingerprint(s).is_some_and(|fp| seen.get(&s.pane.id) != Some(&fp));
    let extras = json!({
        "state": st.map(|x| x.kind).unwrap_or("running"),
        "state_at": st.map(|x| x.since),
        "task": s.task,
        "state_approx": approx,
        "state_source": st.map(|x| x.source),
        "latest_request": s.latest_request,
        "latest_response": s.latest_response,
        "activity": s.activity,
        "pending_questions": s.pending_questions,
        "recent_links": s.recent_links,
        "bell": s.bell,
        "unseen": unseen,
        "event": null,
        "tool": null,
        "message": null,
        "session_id": st.and_then(|x| x.session_id.clone()),
    });
    if let Value::Object(map) = extras {
        obj.extend(map);
    }
}

pub(super) fn session_json(s: &Session, seen: &HashMap<String, String>, settling: &HashSet<String>) -> Value {
    let mut base = json!({
        "pane": s.pane.id,
        "target": format!("{}:{}.{}", s.pane.session, s.pane.window, s.pane.pane),
        "window_name": s.pane.window_name,
        "tmux_session": s.pane.session,
        "window_index": s.pane.window,
        "pane_index": s.pane.pane,
        "position": { "top": s.pane.top, "left": s.pane.left },
        "agent": s.agent.map(procs::Agent::as_str).or(s.ext_agent.as_deref()).unwrap_or("shell"),
        "pid": s.pid,
        "cwd": &s.cwd,
        "branch": &s.branch,
        "started": s.started,
        "headless": s.headless,
        "name": s.label.name,
        "project": s.label.project,
        "label_problem": s.label.problem,
    });
    if let Value::Object(ref mut obj) = base {
        insert_state_fields(obj, s, seen, settling);
    }
    base
}

/// `overlord scan`: print detected sessions (debugging aid).
pub fn print_scan() {
    let panes = tmux::list_panes();
    println!("{} tmux panes", panes.len());
    for p in panes {
        let found = procs::find_agent(p.pid, 3);
        println!(
            "{} pid={} argv={:?} exe={:?} -> {:?}",
            p.id,
            p.pid,
            procs::argv(p.pid),
            procs::exe_path(p.pid),
            found.map(|(pid, a)| (pid, a.as_str()))
        );
    }
}
