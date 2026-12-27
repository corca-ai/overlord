use super::activity::clip_activity;
use super::log::Log;
use super::parse::request_prefix;
use super::{State, Task};
use crate::procs::{self, Agent};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(super) fn home(_var: &str, default: &str) -> PathBuf {
    crate::state_file("home").join(default)
}

#[cfg(not(test))]
pub(super) fn home(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(default))
}

pub(crate) fn codex_home() -> PathBuf {
    home("CODEX_HOME", ".codex")
}

pub(super) fn is_rollout(p: &Path) -> bool {
    p.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.starts_with("rollout-") && s.ends_with(".jsonl"))
}

pub(super) fn is_valid_claude_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn find_claude_project_log(claude_home: &Path, id: &str) -> Option<PathBuf> {
    let candidates = std::fs::read_dir(claude_home.join("projects"))
        .ok()?
        .flatten()
        .map(|e| e.path().join(format!("{id}.jsonl")))
        .filter(|p| p.is_file())
        .collect::<Vec<_>>();
    (candidates.len() == 1).then(|| candidates[0].clone())
}

pub(super) fn claude_task(log: Option<&Log>, state: Option<&State>) -> Option<Task> {
    let mut task = log.and_then(|l| l.task.clone());
    let Some(state) = state else { return task };
    if state.kind == "working" {
        match &mut task {
            Some(t) if t.finished_at.is_some_and(|end| state.since <= end) => {
                t.started_at = t.started_at.min(state.since);
                t.finished_at = None;
            }
            Some(t) if t.finished_at.is_none() => {}
            _ => {
                task = Some(Task {
                    started_at: state.since,
                    finished_at: None,
                });
            }
        }
    }
    if state.kind == "idle" {
        if let Some(open) = &mut task {
            open.finish(state.since);
        }
        // Idle since before the task began: the end was not recorded.
        if task.as_ref().is_some_and(|t| t.finished_at.is_none()) {
            task = None;
        }
    }
    task
}

/// A turn cut short by the end of its process stays open in the transcript. Whoever resumed
/// it since has not gone on with it.
pub(super) fn end_orphaned_turn(state: &mut State, log: &Log, pid: i32) {
    if state.kind == "working" && written_before(log, pid) {
        state.kind = "idle";
        state.since = written_at(log).max(state.since);
    }
}

fn written_at(log: &Log) -> u64 {
    u64::try_from(log.modified / 1_000_000).unwrap_or(0)
}

fn written_before(log: &Log, pid: i32) -> bool {
    procs::bsd_info(pid).is_some_and(|p| written_at(log) < p.start_secs * 1000)
}

/// The questions that wait for an answer. With the process that asked, the turn is gone and
/// nobody listens for one, except to those that outlive a turn.
pub(super) fn open_questions(log: Option<&Log>, state: Option<&State>, pid: i32) -> usize {
    let Some(log) = log.filter(|l| l.questions.count() > 0) else {
        return 0;
    };
    let idle = state.is_some_and(|s| s.kind == "idle" && s.source == "claude_session");
    if idle || written_before(log, pid) {
        log.questions.count_lasting()
    } else {
        log.questions.count()
    }
}

/// Longer than most Stop hooks take.
const STOP_HOOK_MS: u64 = 20_000;

/// Claude Code keeps its status busy after a turn while it has a teammate, even one that
/// waits for a message like the session itself. Its transcript tells:
/// the main chain ended with the turn's final answer, and the status has not changed
/// since. A status written later is that of a turn the transcript does not show yet.
/// A Stop hook runs between the two as well, and may send the agent back to work: only
/// what stays so for a while is over.
/// The session is still working while agents it started are. Returns whether it is only that.
pub(super) fn claude_between_turns(
    state: &mut Option<State>,
    log: Option<&Log>,
    agents_at_work: impl FnOnce() -> bool,
) -> bool {
    if let Some(state) = state
        .as_mut()
        .filter(|s| s.kind == "working" && s.source == "claude_session")
        && let Some(ended) = log.and_then(|l| l.turn_ended).filter(|ended| state.since <= *ended)
    {
        if agents_at_work() {
            return true;
        }
        if crate::now_ms().saturating_sub(ended) < STOP_HOOK_MS {
            return false;
        }
        state.kind = "idle";
        state.since = ended;
        state.source = "claude_turn_ended";
    }
    false
}

pub(super) fn parse_claude_state(v: &Value, start: u64, session_id: &Option<String>) -> Option<State> {
    let kind = match v["status"].as_str()? {
        "busy" | "working" | "running" | "thinking" => "working",
        // "shell": the turn is over and only a background shell is still running.
        "idle" | "shell" => "idle",
        "waiting" | "permission" | "input" => "needs_you",
        _ => return None,
    };
    let since = v["statusUpdatedAt"].as_u64()?;
    if since < start * 1000 {
        return None;
    }
    Some(State {
        kind,
        since,
        approx: false,
        source: "claude_session",
        session_id: session_id.clone(),
    })
}

pub(super) struct PiBridge {
    pub(super) request: Option<String>,
    pub(super) session_id: Option<String>,
    pub(super) born: u64,
}

fn parse_pi_bridge_fields(v: &Value, born: u64) -> Option<PiBridge> {
    let request = match v.get("latest_request") {
        Some(Value::String(s)) => request_prefix(s),
        Some(Value::Null) => None,
        _ => return None,
    };
    let session_id = v["session_id"]
        .as_str()
        .filter(|id| is_valid_claude_session_id(id))
        .map(String::from);
    Some(PiBridge {
        request,
        session_id,
        born,
    })
}

pub(super) fn pi_request(pid: i32) -> Option<PiBridge> {
    let mut bytes = Vec::new();
    File::open(crate::state_file("pi").join(format!("{pid}.json")))
        .ok()?
        .take(4097)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let born = procs::bsd_info(pid)?.start_secs;
    if v["pid"].as_i64()? != pid as i64 || v["started_at"].as_u64()?.div_euclid(1000).abs_diff(born) > 10 {
        return None;
    }
    parse_pi_bridge_fields(&v, born)
}

pub(super) fn pi_transcript(root: &Path, id: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let path = entry.path();
        let files = if path.is_dir() {
            std::fs::read_dir(path)
                .ok()
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect::<Vec<_>>()
        } else {
            vec![path]
        };
        // Name first: only a matching entry is worth a stat among thousands of sessions.
        candidates.extend(files.into_iter().filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.ends_with(&format!("{id}.jsonl")))
                && p.is_file()
        }));
    }
    (candidates.len() == 1).then(|| candidates.remove(0))
}

pub(super) fn collect_direct_open_files(
    agents: &[(i32, Agent, String, String)],
    claude_home: &Path,
    pi_home: &Path,
    skip_pids: &HashSet<i32>,
    paths: &mut HashSet<PathBuf>,
) -> HashMap<i32, HashSet<PathBuf>> {
    let claude_projects = claude_home.join("projects");
    let pi_sessions = pi_home.join("sessions");
    let mut direct = HashMap::new();
    for (pid, agent, _, _) in agents {
        let files: HashSet<_> = if *agent == Agent::Agy || skip_pids.contains(pid) {
            HashSet::new()
        } else {
            procs::open_files_matching(*pid, |p| match agent {
                Agent::Codex => is_rollout(p),
                Agent::Claude => p.starts_with(&claude_projects) && p.extension().is_some_and(|e| e == "jsonl"),
                Agent::Pi => p.starts_with(&pi_sessions) && p.extension().is_some_and(|e| e == "jsonl"),
                Agent::Agy => false,
            })
            .into_iter()
            .collect()
        };
        paths.extend(files.iter().cloned());
        direct.insert(*pid, files);
    }
    direct
}

type CodexDaemonCache = Option<(Instant, Vec<PathBuf>)>;

const CODEX_DAEMON_TTL: Duration = Duration::from_secs(10);

fn codex_daemon_cache() -> &'static Mutex<CodexDaemonCache> {
    static CACHE: OnceLock<Mutex<CodexDaemonCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub(super) fn collect_codex_daemon_files(paths: &mut HashSet<PathBuf>) {
    if let Some((at, cached)) = crate::fs_util::lock(codex_daemon_cache()).as_ref()
        && at.elapsed() < CODEX_DAEMON_TTL
    {
        paths.extend(cached.iter().cloned());
        return;
    }
    let daemon = home("CODEX_HOME", ".codex").join("app-server-daemon/daemon.pid");
    let files = std::fs::read(daemon)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["pid"].as_i64())
        .and_then(|p| i32::try_from(p).ok())
        .filter(|&pid| procs::is_codex_server(pid))
        .map(|pid| procs::open_files_matching(pid, is_rollout))
        .unwrap_or_default();
    *crate::fs_util::lock(codex_daemon_cache()) = Some((Instant::now(), files.clone()));
    paths.extend(files);
}

pub(super) fn active_activity(log: Option<&Log>, state: Option<&State>, pending_questions: usize) -> Option<String> {
    let active_or_waiting = state.is_some_and(|s| matches!(s.kind, "working" | "needs_you")) || pending_questions > 0;
    if !active_or_waiting {
        return None;
    }
    log.and_then(|l| {
        (pending_questions > 0)
            .then(|| l.questions.first_prompt().and_then(|p| clip_activity(p, 100)))
            .flatten()
            .or_else(|| l.activity.clone())
    })
}
