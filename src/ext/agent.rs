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
const MAX_POLL_MS: u64 = 300_000;

pub struct ExternalAgentObs {
    pub agent_id: String,
    pub obs: Observation,
}

type CacheKey = (String, String);
type CacheEntry = (Instant, Option<Observation>);

/// Panes a guarded input request is about to scan, each with the screen captured for
/// it when the request asks about the input.
fn fresh_requests() -> &'static Mutex<HashMap<String, Option<Value>>> {
    static REQUESTS: OnceLock<Mutex<HashMap<String, Option<Value>>>> = OnceLock::new();
    REQUESTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The next observation of `pane` decides whether input is sent: an adapter with a
/// command is run for it instead of answered from its cache, and receives `screen`
/// (an ANSI capture of the pane and its cursor) to say whether the input is clear.
pub fn expect_fresh(pane: &str, screen: Option<&crate::tmux::Screen>) {
    let screen = screen.and_then(|s| serde_json::to_value(s).ok());
    lock(fresh_requests()).insert(pane.to_string(), screen);
}

pub fn forget_fresh(pane: &str) {
    lock(fresh_requests()).remove(pane);
}

fn cli_cache() -> &'static Mutex<HashMap<CacheKey, CacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, CacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn clear_cli_cache() {
    lock(cli_cache()).clear();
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
        // Only an adapter that vouches for its match can satisfy a caller that names a session.
        approx: !raw.exact,
        source,
        session_id: raw.session_id.filter(|id| !id.is_empty() && id.len() <= 128),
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
        input_clear: raw.input_clear,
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

fn parse_cli_obs(id: &str, res: Result<Value, String>) -> Option<Observation> {
    match res {
        Ok(v) if v.is_object() => match serde_json::from_value::<overlord_core::Observation>(v) {
            Ok(o) => {
                set_last_error(id, None);
                Some(convert_observation(o, "ext_cli"))
            }
            Err(e) => {
                set_last_error(id, Some(format!("invalid observation: {e}")));
                None
            }
        },
        Ok(_) => {
            set_last_error(id, Some("stdout must be a JSON object".into()));
            None
        }
        Err(e) => {
            set_last_error(id, Some(e));
            None
        }
    }
}

fn poll_cli_agent(
    manifest: &ExtensionManifest,
    dir: &Path,
    config: &Value,
    target: (&str, i32, &str),
) -> Option<Observation> {
    let (pane, pid, cwd) = target;
    let cmd = manifest.command.as_deref()?;
    let ttl = Duration::from_millis(
        manifest
            .poll_ms
            .unwrap_or(DEFAULT_POLL_MS)
            .clamp(MIN_POLL_MS, MAX_POLL_MS),
    );
    let key = (manifest.id.clone(), pane.to_string());
    let fresh = lock(fresh_requests()).remove(pane);
    if fresh.is_none()
        && let Some((at, cached)) = lock(cli_cache()).get(&key)
        && at.elapsed() < ttl
    {
        return cached.clone();
    }
    let mut input = json!({ "pane": pane, "pid": pid, "cwd": cwd, "config": config, "now_ms": crate::now_ms() });
    if let Some(Some(screen)) = fresh {
        input["screen"] = screen;
    }
    let obs = parse_cli_obs(
        &manifest.id,
        run_cli(dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT),
    );
    let mut map = lock(cli_cache());
    if map.len() > 256 {
        map.clear();
    }
    map.insert(key, (Instant::now(), obs.clone()));
    obs
}

fn try_file_drop(state_dir: &Path, manifest: &ExtensionManifest, pane: &str) -> Option<ExternalAgentObs> {
    let raw = read_file_drop(state_dir, &manifest.id, pane)?;
    let agent_id = raw
        .agent_id
        .clone()
        .filter(|id| overlord_core::manifest::is_valid_id(id))
        .unwrap_or_else(|| manifest.id.clone());
    Some(ExternalAgentObs {
        agent_id,
        obs: convert_observation(raw, "ext_file_drop"),
    })
}

/// Observes a non-builtin pane against enabled external `agent` extensions.
pub fn observe_external_agent(pane: &str, pid: i32, cwd: &str) -> Option<ExternalAgentObs> {
    let agents = super::enabled_external_agents();
    if agents.is_empty() {
        return None;
    }
    let state_dir = ext_state_dir();
    let guarded = lock(fresh_requests()).contains_key(pane);
    for (manifest, dir, config) in &agents {
        let matched_proc = manifest
            .process_match
            .as_ref()
            .is_some_and(|pm| matches_argv(pid, &pm.argv_contains));
        // A snapshot dropped by a hook cannot be asked anything: for a guarded request
        // the command is run when there is one, and the snapshot is used when there is not.
        let ask = guarded && matched_proc && manifest.command.is_some();
        if !ask
            && (manifest.process_match.is_none() || matched_proc)
            && let Some(obs) = try_file_drop(&state_dir, manifest, pane)
        {
            return Some(obs);
        }
        if matched_proc {
            let obs = poll_cli_agent(manifest, dir, config, (pane, pid, cwd)).unwrap_or_default();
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

    fn raw(v: Value) -> overlord_core::Observation {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn an_external_observation_is_exact_only_when_the_adapter_says_so() {
        let vouched = raw(json!({"state":"idle","session_id":"s-1","exact":true,"input_clear":false}));
        let obs = convert_observation(vouched, "ext_cli");
        let state = obs.state.unwrap();
        assert_eq!((state.approx, state.session_id.as_deref()), (false, Some("s-1")));
        assert_eq!(obs.input_clear, Some(false));
        // What the adapter leaves out is a guess, and nothing is said of the input.
        let bare = convert_observation(raw(json!({"state":"idle","session_id":"s-1"})), "ext_cli");
        assert!(bare.state.unwrap().approx);
        assert_eq!(bare.input_clear, None);
        for unusable in [String::new(), "x".repeat(129)] {
            let obs = convert_observation(
                raw(json!({"state":"idle","session_id":unusable,"exact":true})),
                "ext_cli",
            );
            assert_eq!(obs.state.unwrap().session_id, None);
        }
    }

    fn one_row_screen() -> crate::tmux::Screen {
        crate::tmux::Screen {
            cursor: crate::tmux::Cursor::default(),
            text: "❯ ".into(),
            width: 80,
            height: 1,
            mouse: false,
            mode: String::new(),
        }
    }

    /// Answers `input_clear` only when it is handed a screen, and counts its runs.
    const COMMAND: &str = r#"echo run >> runs; if grep -q '"screen"'; then echo '{"state":"idle","input_clear":true}'; else echo '{"state":"idle"}'; fi"#;

    #[test]
    fn a_guarded_request_runs_the_command_again_and_hands_it_the_screen() {
        let dir = std::env::temp_dir().join(format!("overlord-ext-fresh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest: ExtensionManifest =
            serde_json::from_value(json!({"api_version":1,"id":"fresh-test","kind":"agent","command":COMMAND}))
                .unwrap();
        let poll = || poll_cli_agent(&manifest, &dir, &json!({}), ("%990001", 1, "/tmp")).unwrap();
        let runs = || std::fs::read_to_string(dir.join("runs")).unwrap().lines().count();
        assert_eq!(poll().input_clear, None);
        assert_eq!(
            (poll().input_clear, runs()),
            (None, 1),
            "the second answer came from the cache"
        );
        expect_fresh("%990001", None);
        assert_eq!((poll().input_clear, runs()), (None, 2), "asked again, without a screen");
        let screen = one_row_screen();
        expect_fresh("%990001", Some(&screen));
        assert_eq!((poll().input_clear, runs()), (Some(true), 3));
        // The request is spent: the next scan is an ordinary one again.
        assert_eq!((poll().input_clear, runs()), (Some(true), 3));
        expect_fresh("%990001", Some(&screen));
        forget_fresh("%990001");
        poll();
        assert_eq!(runs(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
