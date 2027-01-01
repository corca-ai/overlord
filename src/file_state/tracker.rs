use super::checkpoint::Checkpoint;
use super::claude_session::claude;
use super::codex::{
    CodexTitleTrack, Served, apply_action_required, apply_served, codex_log, is_current_thread,
    reconcile_codex_title_state, title_thread,
};
use super::log::Log;
use super::sessions::{
    PiBridge, active_activity, claude_between_turns, claude_task, collect_codex_daemon_files,
    collect_direct_open_files, end_orphaned_turn, find_claude_project_log, home, is_valid_claude_session_id,
    open_questions, pi_request, pi_transcript,
};
use super::watch::{STATE, STATE_LOG, TRANSCRIPT, Watched};
use super::{CHECKPOINT_VERSION, KEEP_UNUSED, Observation, SAVE_EVERY, State, subagents};
use crate::fs_util::write_atomic_private;
use crate::procs::{self, Agent};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

struct MatchedLog<'a> {
    path: &'a Path,
    log: &'a Log,
    linked: bool,
}

#[derive(Default)]
pub struct Tracker {
    pub(super) logs: HashMap<PathBuf, Log>,
    claude_paths: HashMap<String, PathBuf>,
    /// The files of background processes that have a pane's conversation.
    claude_jobs: Vec<PathBuf>,
    pi_paths: HashMap<String, PathBuf>,
    codex_titles: HashMap<i32, CodexTitleTrack>,
    codex_served: HashMap<i32, Served>,
    /// Since when a title has shown an approval prompt.
    codex_asked: HashMap<i32, u64>,
    agy: crate::agy::Tracker,
    /// Where checkpoints are kept; `None` keeps nothing between runs.
    store: Option<PathBuf>,
    loaded: bool,
    /// The last checkpoint of each log, including logs that are not open right now.
    pub(super) checkpoints: HashMap<PathBuf, Checkpoint>,
    saved_at: u64,
    written: Vec<u8>,
    checkpoints_dirty: bool,
}

fn transcript_state(log: &Log, source: &'static str, approx: bool) -> Option<State> {
    log.task.as_ref().map(|task| State {
        kind: if task.finished_at.is_some() {
            if log.last_stop_error { "error" } else { "idle" }
        } else {
            "working"
        },
        since: task.finished_at.unwrap_or(task.started_at),
        approx,
        source,
        session_id: log.session_id.clone(),
    })
}

fn sync_checkpoint(checkpoints: &mut HashMap<PathBuf, Checkpoint>, path: &Path, log: &Log, now: u64) -> bool {
    if let Some(known) = checkpoints.get_mut(path) {
        let same = (known.inode, known.offset, known.partial, known.modified)
            == (
                log.inode,
                log.offset,
                log.framer.partial_len() as u64,
                log.modified as i64,
            );
        if same {
            if now.saturating_sub(known.used_at) > 60 * 60 * 1000 {
                known.used_at = now;
                return true;
            }
            return false;
        }
    }
    match log.checkpoint(path, now) {
        Some(cp) => {
            checkpoints.insert(path.to_path_buf(), cp);
            true
        }
        None => checkpoints.remove(path).is_some(),
    }
}

/// `thread` is that of the rollout found for the pane.
fn ask_codex(
    served: &mut HashMap<i32, Served>,
    pid: i32,
    title: &str,
    thread: Option<&str>,
    state: &mut Option<State>,
) {
    let named = title_thread(title);
    let Some(id) = thread.or(named) else { return };
    let Some(kind) = crate::codex_server::thread_state(&home("CODEX_HOME", ".codex"), id) else {
        return;
    };
    apply_served(served, pid, kind, state, crate::now_ms());
    // Without its name in the title, the thread itself is only a guess.
    if let Some(state) = state.as_mut().filter(|_| named.is_some()) {
        state.approx = false;
    }
}

impl Tracker {
    pub fn persistent(store: PathBuf) -> Self {
        Self {
            store: Some(store),
            ..Self::default()
        }
    }

    pub(super) fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        let Some(store) = &self.store else { return };
        let mut bytes = Vec::new();
        if File::open(store)
            .and_then(|f| f.take(16 * 1024 * 1024).read_to_end(&mut bytes))
            .is_err()
        {
            return;
        }
        let Ok(mut saved) = serde_json::from_slice::<Value>(&bytes) else {
            return;
        };
        if saved["version"] != CHECKPOINT_VERSION {
            return;
        }
        let Ok(logs) = serde_json::from_value::<Vec<Checkpoint>>(saved["logs"].take()) else {
            return;
        };
        self.checkpoints = logs.into_iter().map(|c| (c.path.clone(), c)).collect();
        self.written = bytes;
    }

    fn refresh_checkpoints(&mut self, now: u64) {
        let mut dirty = false;
        for (path, log) in &self.logs {
            dirty |= sync_checkpoint(&mut self.checkpoints, path, log, now);
        }
        let before = self.checkpoints.len();
        let logs = &self.logs;
        self.checkpoints.retain(|path, c| {
            logs.contains_key(path) || (now.saturating_sub(c.used_at) < KEEP_UNUSED && path.is_file())
        });
        if dirty || self.checkpoints.len() != before {
            self.checkpoints_dirty = true;
        }
    }

    pub(super) fn save(&mut self, now: u64) {
        let Some(store) = self.store.clone() else { return };
        if now.saturating_sub(self.saved_at) < SAVE_EVERY {
            return;
        }
        self.saved_at = now;
        self.refresh_checkpoints(now);
        if !self.checkpoints_dirty {
            return;
        }
        let mut all = self.checkpoints.values().collect::<Vec<_>>();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        let Ok(bytes) = serde_json::to_vec(&serde_json::json!({ "version": CHECKPOINT_VERSION, "logs": all })) else {
            return;
        };
        if bytes == self.written {
            self.checkpoints_dirty = false;
            return;
        }
        match write_atomic_private(&store, &bytes) {
            Ok(()) => {
                self.written = bytes;
                self.checkpoints_dirty = false;
            }
            Err(e) => eprintln!("overlord: transcript checkpoints: {e}"),
        }
    }

    fn collect_pi_bridges(
        &mut self,
        agents: &[(i32, Agent, String, String)],
        pi_home: &Path,
        paths: &mut HashSet<PathBuf>,
    ) -> HashMap<i32, PiBridge> {
        let bridges: HashMap<_, _> = agents
            .iter()
            .filter(|(_, a, _, _)| *a == Agent::Pi)
            .filter_map(|(pid, _, _, _)| pi_request(*pid).map(|b| (*pid, b)))
            .collect();
        let mut pi_keys = HashSet::new();
        for (pid, bridge) in &bridges {
            let Some(id) = bridge.session_id.as_deref() else {
                continue;
            };
            let key = format!("{pid}:{}:{id}", bridge.born);
            pi_keys.insert(key.clone());
            let cached = self.pi_paths.get(&key).filter(|p| p.is_file()).cloned();
            if let Some(path) = cached.or_else(|| pi_transcript(&pi_home.join("sessions"), id)) {
                self.pi_paths.insert(key, path.clone());
                paths.insert(path);
            }
        }
        self.pi_paths.retain(|k, _| pi_keys.contains(k));
        bridges
    }

    fn resolve_claude_log(&mut self, key: String, claude_home: &Path, id: &str) -> Option<PathBuf> {
        let cached = self.claude_paths.get(&key).filter(|p| p.is_file()).cloned();
        let path = cached.or_else(|| find_claude_project_log(claude_home, id))?;
        self.claude_paths.insert(key, path.clone());
        Some(path)
    }

    fn collect_claude_sessions(
        &mut self,
        agents: &[(i32, Agent, String, String)],
        claude_home: &Path,
        paths: &mut HashSet<PathBuf>,
    ) -> (HashMap<i32, Option<State>>, HashMap<i32, PathBuf>) {
        let (mut native, mut claude_logs, mut live_keys) = (HashMap::new(), HashMap::new(), HashSet::new());
        self.claude_jobs.clear();
        for (pid, ..) in agents.iter().filter(|(_, a, _, _)| *a == Agent::Claude) {
            let Some(info) = procs::bsd_info(*pid) else { continue };
            let Some(session) = claude(claude_home, *pid, info.start_secs) else {
                continue;
            };
            native.insert(*pid, session.state);
            self.claude_jobs.extend(session.job);
            let Some(id) = session.id.filter(|id| is_valid_claude_session_id(id)) else {
                continue;
            };
            let key = format!("{pid}:{}:{id}", info.start_secs);
            live_keys.insert(key.clone());
            if let Some(path) = self.resolve_claude_log(key, claude_home, &id) {
                paths.insert(path.clone());
                claude_logs.insert(*pid, path);
            }
        }
        self.claude_paths.retain(|k, _| live_keys.contains(k));
        (native, claude_logs)
    }

    fn refresh_tracked_logs(&mut self, paths: &HashSet<PathBuf>) {
        self.load();
        self.logs.retain(|p, _| paths.contains(p));
        for path in paths {
            // A log this daemon has read before continues from where it stopped.
            if !self.logs.contains_key(path)
                && let Some(log) = self.checkpoints.remove(path).and_then(Log::restore)
            {
                self.logs.insert(path.clone(), log);
            }
            if self.logs.entry(path.clone()).or_default().refresh(path).is_err() {
                self.logs.remove(path);
            }
        }
        self.save(crate::now_ms());
    }

    fn observe_claude(
        &self,
        pid: i32,
        exact: Option<&HashSet<PathBuf>>,
        native: &HashMap<i32, Option<State>>,
        claude_logs: &HashMap<i32, PathBuf>,
    ) -> Observation {
        let path = claude_logs
            .get(&pid)
            .or_else(|| exact.filter(|s| s.len() == 1).and_then(|s| s.iter().next()));
        let log = path.and_then(|p| self.logs.get(p));
        let mut state = native
            .get(&pid)
            .cloned()
            .flatten()
            .or_else(|| log.and_then(|l| transcript_state(l, "claude_transcript", true)));
        let delegated = claude_between_turns(&mut state, log, || {
            path.is_some_and(|p| subagents::at_work(p, SystemTime::now()))
        });
        let task = claude_task(log, state.as_ref());
        let pending_questions = open_questions(log, state.as_ref(), pid);
        let activity = active_activity(log, state.as_ref(), pending_questions)
            .or_else(|| delegated.then(|| "Waiting for subagent…".into()));
        Observation {
            state,
            task,
            pending_questions,
            latest_request: log.and_then(|l| l.latest_request.clone()),
            latest_response: log.and_then(|l| l.latest_response.clone()),
            activity,
            recent_links: log.map_or_else(Vec::new, |l| l.recent_links.clone()),
            transcript: path.cloned(),
        }
    }

    fn observe_codex(
        &mut self,
        pane: &(i32, Agent, String, String),
        agents: &[(i32, Agent, String, String)],
        exact: Option<&HashSet<PathBuf>>,
    ) -> Observation {
        let (pid, _, cwd, title) = pane;
        let unique = agents
            .iter()
            .filter(|(_, a, c, _)| *a == Agent::Codex && c == cwd)
            .count()
            == 1;
        let found = codex_log(&self.logs, cwd, exact, title, unique);
        let mut state = found.and_then(|(path, log)| {
            let mut state = log.state.clone()?;
            state.approx = !is_current_thread(path, exact, title);
            end_orphaned_turn(&mut state, log, *pid);
            Some(state)
        });
        if !apply_action_required(&mut self.codex_asked, *pid, title, &mut state) {
            reconcile_codex_title_state(&mut self.codex_titles, *pid, title, found, &mut state);
        }
        let (transcript, log) = found.unzip();
        let thread = log.and_then(|log| log.session_id.as_deref());
        ask_codex(&mut self.codex_served, *pid, title, thread, &mut state);
        let pending_questions = open_questions(log, state.as_ref(), *pid);
        Observation {
            activity: active_activity(log, state.as_ref(), pending_questions),
            task: claude_task(log, state.as_ref()),
            state,
            pending_questions,
            latest_request: log.and_then(|l| l.latest_request.clone()),
            latest_response: log.and_then(|l| l.latest_response.clone()),
            recent_links: log.map_or_else(Vec::new, |l| l.recent_links.clone()),
            transcript: transcript.cloned(),
        }
    }

    fn match_other_log(
        &self,
        agent: Agent,
        cwd: &str,
        exact: Option<&HashSet<PathBuf>>,
        bridge_id: Option<&str>,
    ) -> Option<MatchedLog<'_>> {
        let candidates: Vec<_> = self
            .logs
            .iter()
            .filter(|(p, l)| {
                let linked = bridge_id.is_some() && l.session_id.as_deref() == bridge_id;
                l.agent == Some(agent)
                    && l.user
                    && (l.cwd == cwd || exact.is_some_and(|s| s.contains(*p)) || linked)
                    && (exact.is_none_or(HashSet::is_empty) || exact.is_some_and(|s| s.contains(*p)) || linked)
                    && bridge_id.is_none_or(|id| l.session_id.as_deref() == Some(id))
            })
            .collect();
        if candidates.len() != 1 {
            return None;
        }
        let (path, log) = candidates[0];
        let linked = bridge_id.is_some() && log.session_id.as_deref() == bridge_id;
        Some(MatchedLog { path, log, linked })
    }

    fn build_other_observation(
        (pid, agent): (i32, Agent),
        matched: MatchedLog<'_>,
        exact: Option<&HashSet<PathBuf>>,
        bridge: Option<&PiBridge>,
    ) -> Observation {
        let MatchedLog { path, log, linked } = matched;
        let mut state = match agent {
            Agent::Pi => transcript_state(log, "pi_transcript", false),
            _ => log.state.clone(),
        };
        if let Some(state) = &mut state {
            end_orphaned_turn(state, log, pid);
            state.approx = !linked && !exact.is_some_and(|s| s.contains(path));
        }
        let latest_response = bridge
            .is_none_or(|b| b.request == log.latest_request)
            .then(|| log.latest_response.clone())
            .flatten();
        let pending_questions = open_questions(Some(log), state.as_ref(), pid);
        Observation {
            activity: active_activity(Some(log), state.as_ref(), pending_questions),
            task: claude_task(Some(log), state.as_ref()),
            state,
            pending_questions,
            latest_request: bridge.map_or_else(|| log.latest_request.clone(), |b| b.request.clone()),
            latest_response,
            recent_links: log.recent_links.clone(),
            transcript: Some(path.to_path_buf()),
        }
    }

    fn observe_other(
        &self,
        pane: &(i32, Agent, String, String),
        agents: &[(i32, Agent, String, String)],
        exact: Option<&HashSet<PathBuf>>,
        bridge: Option<&PiBridge>,
    ) -> Observation {
        let (pid, agent, cwd, _) = pane;
        let bridge_id = bridge.and_then(|b| b.session_id.as_deref());
        let unique_pane = agents.iter().filter(|(_, a, c, _)| a == agent && c == cwd).count() == 1;
        let fallback = || Observation {
            latest_request: bridge.and_then(|b| b.request.clone()),
            ..Observation::default()
        };
        let Some(matched) = self.match_other_log(*agent, cwd, exact, bridge_id) else {
            return fallback();
        };
        if exact.is_none_or(HashSet::is_empty) && !matched.linked && (!unique_pane || *agent != Agent::Codex) {
            return fallback();
        }
        Self::build_other_observation((*pid, *agent), matched, exact, bridge)
    }

    fn retain_active(&mut self, agents: &[(i32, Agent, String, String)]) {
        self.agy.retain(
            agents
                .iter()
                .filter(|(_, a, _, _)| *a == Agent::Agy)
                .map(|(p, _, _, _)| *p),
        );
        let is_codex = |pid: &i32| agents.iter().any(|(p, a, _, _)| p == pid && *a == Agent::Codex);
        self.codex_titles.retain(|pid, _| is_codex(pid));
        self.codex_served.retain(|pid, _| is_codex(pid));
        self.codex_asked.retain(|pid, _| is_codex(pid));
    }

    /// The files whose change may change what the next scan of these panes finds.
    pub fn watched(&self, agents: impl Iterator<Item = (i32, Agent)>) -> Vec<Watched> {
        let sessions = home("CLAUDE_CONFIG_DIR", ".claude").join("sessions");
        let mut files: Vec<_> = agents
            .filter_map(|(pid, agent)| match agent {
                Agent::Claude => Some((sessions.join(format!("{pid}.json")), STATE)),
                Agent::Pi => Some((crate::state_file("pi").join(format!("{pid}.json")), STATE)),
                Agent::Codex | Agent::Agy => None,
            })
            .collect();
        files.extend(self.claude_jobs.iter().map(|path| (path.clone(), STATE)));
        let claude: HashSet<_> = self.claude_paths.values().collect();
        // Also a session that starts.
        files.push((sessions, STATE));
        let shown = self.logs.iter().filter(|(_, log)| !log.is_subagent());
        files.extend(shown.map(|(path, _)| {
            let gap = if claude.contains(path) { TRANSCRIPT } else { STATE_LOG };
            (path.clone(), gap)
        }));
        files.extend(self.agy.watched().map(|path| (path, STATE_LOG)));
        files
    }

    /// Input contains every visible pane, so cwd fallback can reject ambiguous matches.
    pub fn scan(&mut self, agents: &[(i32, Agent, String, String)]) -> Vec<Observation> {
        self.retain_active(agents);
        let claude_home = home("CLAUDE_CONFIG_DIR", ".claude");
        let pi_home = home("PI_CODING_AGENT_DIR", ".pi/agent");
        let mut paths = HashSet::new();
        let bridges = self.collect_pi_bridges(agents, &pi_home, &mut paths);
        let (native, claude_logs) = self.collect_claude_sessions(agents, &claude_home, &mut paths);
        let mut skip_open_files: HashSet<i32> = claude_logs.keys().copied().collect();
        for (&pid, b) in &bridges {
            if b.session_id.is_some() {
                skip_open_files.insert(pid);
            }
        }
        let direct = collect_direct_open_files(agents, &claude_home, &pi_home, &skip_open_files, &mut paths);
        if agents.iter().any(|(_, a, _, _)| *a == Agent::Codex) {
            collect_codex_daemon_files(&mut paths);
        }
        self.refresh_tracked_logs(&paths);
        agents
            .iter()
            .map(|pane| match pane.1 {
                a if !crate::ext::is_enabled(a.as_str()) => Observation::default(),
                Agent::Agy => self.agy.observe(pane.0),
                Agent::Claude => self.observe_claude(pane.0, direct.get(&pane.0), &native, &claude_logs),
                Agent::Codex => self.observe_codex(pane, agents, direct.get(&pane.0)),
                _ => self.observe_other(pane, agents, direct.get(&pane.0), bridges.get(&pane.0)),
            })
            .collect()
    }
}
