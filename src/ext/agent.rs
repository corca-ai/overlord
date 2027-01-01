//! External `AgentAdapter` observation: file-state drop (`~/.overlord/ext-state/`)
//! and low-frequency `process_match` stateless CLI polling with per-pane caching.

use super::{ext_state_dir, set_last_error};
use crate::file_state::{Observation, State, Task};
use crate::fs_util::lock;
use crate::procs;
use overlord_core::{DEFAULT_MAX_STDOUT, ExtensionKind, ExtensionManifest, read_file_drop, run_cli};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const DEFAULT_POLL_MS: u64 = 10_000;
const MIN_POLL_MS: u64 = 5_000;
const MAX_POLL_MS: u64 = 300_000;

pub struct ExternalAgentObs {
    pub agent_id: String,
    pub obs: Observation,
}

type CacheKey = (String, String);
/// What an extension told of a pane whose program had this process id, and when. Without a time
/// it is asked again at the next look.
#[derive(Clone)]
struct CacheEntry {
    program: i32,
    at: Option<Instant>,
    told: Option<Observation>,
    failed: u8,
}

/// How often in a row an extension may fail before what it told no longer stands.
const MAX_FAILURES: u8 = 3;

static CLI_CACHE: Mutex<BTreeMap<CacheKey, CacheEntry>> = Mutex::new(BTreeMap::new());

/// Asks every extension again. Until it answers, what it told before still stands: a gap would
/// look like the end of what the agent does.
pub(super) fn expire_cli_cache() {
    for entry in lock(&CLI_CACHE).values_mut() {
        entry.at = None;
    }
}

fn static_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "working" => Some("working"),
        "idle" => Some("idle"),
        "needs_you" => Some("needs_you"),
        "error" => Some("error"),
        _ => None,
    }
}

/// The program that is asked about (if known), its state, and since when.
type Dated = (Option<i32>, &'static str, u64);

/// When the program entered the state. One that tells no time is in it since this was first
/// seen: that it says so again, or writes its file again, is no news.
fn entered(key: CacheKey, program: Option<i32>, kind: &'static str, seen_at: u64) -> u64 {
    static FIRST_SEEN: Mutex<BTreeMap<CacheKey, Dated>> = Mutex::new(BTreeMap::new());
    let mut known = lock(&FIRST_SEEN);
    if let Some((_, _, since)) = known.get(&key).filter(|k| (k.0, k.1) == (program, kind)) {
        return *since;
    }
    if known.len() > 256 {
        known.clear();
    }
    known.insert(key, (program, kind, seen_at));
    seen_at
}

fn convert_observation(
    raw: overlord_core::Observation,
    source: &'static str,
    since: impl FnOnce(&'static str) -> u64,
) -> Observation {
    let state = raw.state.as_deref().and_then(static_kind).map(|kind| State {
        kind,
        since: raw.state_at.unwrap_or_else(|| since(kind)),
        approx: true,
        source,
        session_id: None,
    });
    let task = raw.task.map(|t| Task {
        started_at: t.started_at,
        finished_at: t.finished_at,
    });
    Observation {
        state,
        task,
        latest_request: raw.latest_request,
        latest_response: raw.latest_response,
        activity: raw.activity,
        pending_questions: raw.pending_questions,
        recent_links: raw.recent_links,
        transcript: None,
    }
}

/// The process of the pane whose command line holds one of the texts.
fn find_program(pid: i32, needles: &[String]) -> Option<i32> {
    let mut stack = vec![(pid, 0u8)];
    while let Some((cur, depth)) = stack.pop() {
        if let Some(args) = procs::argv(cur) {
            let joined = args.join(" ");
            if needles.iter().any(|n| !n.is_empty() && joined.contains(n.as_str())) {
                return Some(cur);
            }
        }
        if depth < 2 {
            for child in procs::children(cur) {
                stack.push((child, depth + 1));
            }
        }
    }
    None
}

fn parse_cli_obs(key: &CacheKey, program: i32, res: Result<Value, String>) -> Option<Observation> {
    let told = res.and_then(|v| {
        if !v.is_object() {
            return Err("stdout must be a JSON object".into());
        }
        serde_json::from_value::<overlord_core::Observation>(v).map_err(|e| format!("invalid observation: {e}"))
    });
    set_last_error(&key.0, told.as_ref().err().cloned());
    told.ok().map(|raw| {
        convert_observation(raw, "ext_cli", |kind| {
            entered(key.clone(), Some(program), kind, crate::now_ms())
        })
    })
}

/// An extension told something new, which nobody has looked at yet.
static NEWS: AtomicBool = AtomicBool::new(false);

pub fn take_news() -> bool {
    NEWS.swap(false, Ordering::Relaxed)
}

/// Keeps what was told, or after a failure what was told before it.
fn remember(key: CacheKey, program: i32, told: Option<Observation>) {
    let mut known = lock(&CLI_CACHE);
    let last = known.remove(&key).filter(|last| last.program == program);
    let failed = match (&told, &last) {
        (Some(_), _) => 0,
        (None, last) => last.as_ref().map_or(0, |last| last.failed).saturating_add(1),
    };
    let before = last.and_then(|last| last.told);
    let told = told.or_else(|| before.clone().filter(|_| failed < MAX_FAILURES));
    if told != before {
        NEWS.store(true, Ordering::Relaxed);
    }
    if known.len() > 256 {
        known.clear();
    }
    let at = Some(Instant::now());
    known.insert(
        key,
        CacheEntry {
            program,
            at,
            told,
            failed,
        },
    );
}

/// What the extension last told of the program. It is asked again, in the background, when that
/// is old: the list of sessions, which everybody waits for, does not wait for it.
fn poll_cli_agent(
    (manifest, dir, config): &(ExtensionManifest, PathBuf, Value),
    (pane, pid, program, cwd): (&str, i32, i32, &str),
) -> Option<Observation> {
    static RUNNING: Mutex<BTreeSet<CacheKey>> = Mutex::new(BTreeSet::new());
    let cmd = manifest.command.clone()?;
    let ttl = Duration::from_millis(
        manifest
            .poll_ms
            .unwrap_or(DEFAULT_POLL_MS)
            .clamp(MIN_POLL_MS, MAX_POLL_MS),
    );
    let key = (manifest.id.clone(), pane.to_string());
    let known = lock(&CLI_CACHE)
        .get(&key)
        .filter(|known| known.program == program)
        .cloned();
    let (at, told) = known.map_or((None, None), |known| (known.at, known.told));
    if at.is_some_and(|at| at.elapsed() < ttl) || !lock(&RUNNING).insert(key.clone()) {
        return told;
    }
    let input = json!({ "pane": pane, "pid": pid, "cwd": cwd, "config": config, "now_ms": crate::now_ms() });
    let (dir, timeout_ms, asked) = (dir.clone(), manifest.timeout_ms, key.clone());
    let ask = move || {
        let answer = run_cli(&dir, &cmd, &input, timeout_ms, DEFAULT_MAX_STDOUT);
        let told = parse_cli_obs(&asked, program, answer);
        remember(asked.clone(), program, told);
        lock(&RUNNING).remove(&asked);
    };
    if std::thread::Builder::new().name("ext-agent".into()).spawn(ask).is_err() {
        lock(&RUNNING).remove(&key);
    }
    told
}

fn try_file_drop(
    state_dir: &Path,
    manifest: &ExtensionManifest,
    pane: &str,
    program: Option<i32>,
) -> Option<ExternalAgentObs> {
    let born = program
        .and_then(procs::bsd_info)
        .map(|p| SystemTime::UNIX_EPOCH + Duration::from_secs(p.start_secs));
    let (raw, written) = read_file_drop(state_dir, &manifest.id, pane, born)?;
    let agent_id = raw
        .agent_id
        .clone()
        .filter(|id| overlord_core::manifest::is_valid_id(id))
        .unwrap_or_else(|| manifest.id.clone());
    Some(ExternalAgentObs {
        agent_id,
        obs: convert_observation(raw, "ext_file_drop", |kind| {
            entered((manifest.id.clone(), pane.into()), program, kind, written)
        }),
    })
}

/// Observes a non-builtin pane against enabled external `agent` extensions.
pub fn observe_external_agent(pane: &str, pid: i32, cwd: &str) -> Option<ExternalAgentObs> {
    let agents = super::enabled_external(ExtensionKind::Agent);
    if agents.is_empty() {
        return None;
    }
    let state_dir = ext_state_dir();
    for agent in &agents {
        let manifest = &agent.0;
        let program = manifest
            .process_match
            .as_ref()
            .and_then(|pm| find_program(pid, &pm.argv_contains));
        if (manifest.process_match.is_none() || program.is_some())
            && let Some(obs) = try_file_drop(&state_dir, manifest, pane, program)
        {
            return Some(obs);
        }
        if let Some(program) = program {
            let obs = poll_cli_agent(agent, (pane, pid, program, cwd)).unwrap_or_default();
            return Some(ExternalAgentObs {
                agent_id: manifest.id.clone(),
                obs,
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_extension_that_fails_keeps_what_it_told_for_a_while() {
        let key = || ("flaky".to_string(), "%91".to_string());
        let told = |program| {
            let known = lock(&CLI_CACHE).get(&key()).cloned();
            known.filter(|k| k.program == program).and_then(|k| k.told).is_some()
        };
        let answer = || parse_cli_obs(&key(), 7, Ok(json!({"state": "working"})));
        remember(key(), 7, answer());
        for failure in 1..MAX_FAILURES {
            remember(key(), 7, None);
            assert!(told(7), "after {failure}");
        }
        remember(key(), 7, None);
        assert!(!told(7), "it is gone for good");
        remember(key(), 7, answer());
        remember(key(), 8, None);
        assert!(!told(8), "another program");
    }
}
