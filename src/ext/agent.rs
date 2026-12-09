//! External `AgentAdapter` observation: file-state drop (`~/.overlord/ext-state/`)
//! and low-frequency `process_match` stateless CLI polling with per-pane caching.

use super::{ext_state_dir, set_last_error};
use crate::file_state::{Observation, State, Task};
use crate::fs_util::lock;
use crate::procs;
use overlord_core::{DEFAULT_MAX_STDOUT, ExtensionManifest, read_file_drop, run_cli};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const DEFAULT_POLL_MS: u64 = 10_000;
const MIN_POLL_MS: u64 = 5_000;

pub struct ExternalAgentObs {
    pub agent_id: String,
    pub obs: Observation,
}

type CacheKey = (String, String);
type CacheEntry = (Instant, Option<Observation>);

fn cli_cache() -> &'static Mutex<HashMap<CacheKey, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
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

fn convert_observation(raw: overlord_core::Observation, source: &'static str) -> Observation {
    let state = raw.state.as_deref().and_then(static_kind).map(|kind| State {
        kind,
        since: raw.state_at.unwrap_or_else(crate::now_ms),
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
    }
}

fn matches_argv(pid: i32, needles: &[String]) -> bool {
    if needles.is_empty() {
        return false;
    }
    let mut stack = vec![(pid, 0u8)];
    while let Some((cur, depth)) = stack.pop() {
        if let Some(args) = procs::argv(cur) {
            let joined = args.join(" ");
            if needles.iter().any(|n| !n.is_empty() && joined.contains(n.as_str())) {
                return true;
            }
        }
        if depth < 2 {
            for child in procs::children(cur) {
                stack.push((child, depth + 1));
            }
        }
    }
    false
}

fn poll_cli_agent(
    manifest: &ExtensionManifest,
    dir: &Path,
    config: &Value,
    target: (&str, i32, &str),
) -> Option<Observation> {
    let (pane, pid, cwd) = target;
    let cmd = manifest.command.as_deref()?;
    let ttl = Duration::from_millis(manifest.poll_ms.unwrap_or(DEFAULT_POLL_MS).max(MIN_POLL_MS));
    let key = (manifest.id.clone(), pane.to_string());
    if let Some((at, cached)) = lock(cli_cache()).get(&key)
        && at.elapsed() < ttl
    {
        return cached.clone();
    }
    let input = json!({ "pane": pane, "pid": pid, "cwd": cwd, "config": config, "now_ms": crate::now_ms() });
    let obs = match run_cli(dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT) {
        Ok(v) if v.is_object() => {
            set_last_error(&manifest.id, None);
            serde_json::from_value::<overlord_core::Observation>(v)
                .ok()
                .map(|o| convert_observation(o, "ext_cli"))
        }
        Ok(_) => None,
        Err(e) => {
            set_last_error(&manifest.id, Some(e));
            None
        }
    };
    let mut map = lock(cli_cache());
    if map.len() > 256 {
        map.clear();
    }
    map.insert(key, (Instant::now(), obs.clone()));
    obs
}

/// Observes a non-builtin pane against enabled external `agent` extensions.
pub fn observe_external_agent(pane: &str, pid: i32, cwd: &str) -> Option<ExternalAgentObs> {
    let agents = super::enabled_external_agents();
    if agents.is_empty() {
        return None;
    }
    let state_dir = ext_state_dir();
    for (manifest, dir, config) in &agents {
        if let Some(raw) = read_file_drop(&state_dir, &manifest.id, pane) {
            let agent_id = raw.agent_id.clone().unwrap_or_else(|| manifest.id.clone());
            return Some(ExternalAgentObs {
                agent_id,
                obs: convert_observation(raw, "ext_file_drop"),
            });
        }
        if let Some(pm) = &manifest.process_match
            && matches_argv(pid, &pm.argv_contains)
        {
            let obs = poll_cli_agent(manifest, dir, config, (pane, pid, cwd)).unwrap_or_default();
            return Some(ExternalAgentObs {
                agent_id: manifest.id.clone(),
                obs,
            });
        }
    }
    None
}
