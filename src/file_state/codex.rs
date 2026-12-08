use super::State;
use super::log::Log;
use crate::procs::{self, Agent};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Codex emits each title item separated by ` | ` and truncates a UUID to
/// 29 characters plus `...`. Only accept a UUID-shaped final item, never a
/// substring of a thread name or directory. The config keeps thread-id last.
pub(super) fn title_thread(title: &str) -> Option<&str> {
    let item = title.rsplit(" | ").next()?.trim();
    let prefix = item.strip_suffix("...").or_else(|| item.strip_suffix('…'));
    let id = prefix.unwrap_or(item);
    if (prefix.is_some() && id.len() != 29) || (prefix.is_none() && id.len() != 36) {
        return None;
    }
    id.bytes()
        .enumerate()
        .all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
        .then_some(id)
}

pub(super) fn title_run_state(title: &str) -> Option<&'static str> {
    title_thread(title)?;
    match title.split(" | ").next()?.trim() {
        "Ready" => Some("idle"),
        "Working" => Some("working"),
        "Waiting" => Some("needs_you"),
        _ => None,
    }
}

fn title_state(kind: &'static str, since: u64) -> State {
    State {
        kind,
        since,
        approx: true,
        source: "codex_title",
        session_id: None,
    }
}

// A verified Codex title supplies initial state (Ready / Working / Waiting) before
// a rollout exists or when a long turn's start fell out of the 4 MiB tail.
pub(super) fn codex_initial_state(
    seen: &mut HashMap<i32, (u64, String, State)>,
    pid: i32,
    born: u64,
    title: &str,
    now: u64,
) -> Option<State> {
    let kind = title_run_state(title)?;
    let id = title_thread(title)?;
    let entry = seen
        .entry(pid)
        .or_insert_with(|| (born, id.into(), title_state(kind, now)));
    let same_thread = entry.0 == born && (entry.1 == id || entry.1.starts_with(id) || id.starts_with(entry.1.as_str()));
    if !same_thread || entry.2.kind != kind {
        *entry = (born, id.into(), title_state(kind, now));
    } else if id.len() > entry.1.len() {
        entry.1 = id.into();
    }
    Some(entry.2.clone())
}

pub(super) fn codex_log<'a>(
    logs: &'a HashMap<PathBuf, Log>,
    cwd: &str,
    exact: Option<&HashSet<PathBuf>>,
    title: &str,
    unique_pane: bool,
) -> Option<(&'a PathBuf, &'a Log)> {
    let id = title_thread(title);
    let mut candidates = logs.iter().filter(|(path, log)| {
        if log.agent != Some(Agent::Codex) || !log.user {
            return false;
        }
        if let Some(id) = id {
            return log.session_id.as_deref().is_some_and(|s| s.starts_with(id));
        }
        (log.cwd == cwd || exact.is_some_and(|s| s.contains(*path)))
            && (exact.is_none_or(HashSet::is_empty) || exact.is_some_and(|s| s.contains(*path)))
    });
    let found = candidates.next()?;
    if candidates.next().is_some() {
        return None;
    }
    (id.is_some() || exact.is_some_and(|s| s.contains(found.0)) || unique_pane).then_some(found)
}

fn rollout_quiet_ms(found: Option<(&PathBuf, &Log)>) -> u64 {
    found.map_or(u64::MAX, |(_, l)| {
        let mtime_ms = u64::try_from(l.modified / 1_000_000).unwrap_or(0);
        crate::now_ms().saturating_sub(mtime_ms)
    })
}

pub(super) fn reconcile_codex_title_state(
    codex_titles: &mut HashMap<i32, (u64, String, State)>,
    pid: i32,
    title: &str,
    found: Option<(&PathBuf, &Log)>,
    state: &mut Option<State>,
) {
    let title_kind = title_run_state(title);
    if state.is_none() {
        let now = crate::now_ms();
        *state =
            procs::bsd_info(pid).and_then(|info| codex_initial_state(codex_titles, pid, info.start_secs, title, now));
        return;
    }
    let (Some(st), Some(tk)) = (state.as_mut(), title_kind) else {
        return;
    };
    if st.kind == tk {
        return;
    }
    // If the live TUI says Working/Waiting, trust it immediately.
    // If the rollout still says working while the TUI says Ready, only
    // override once the rollout file has been quiet for 15s.
    if tk != "idle" || st.kind != "working" || rollout_quiet_ms(found) >= 15_000 {
        st.kind = tk;
    }
}
