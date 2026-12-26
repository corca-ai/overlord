use super::State;
use super::log::Log;
use crate::procs::{self, Agent};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

/// The status Codex's default title shows while an approval prompt is up, blinking
/// between `[ . ]` and `[ ! ]`. It needs no thread id: the title is the pane's own, and
/// the rollout it qualifies says only that the turn is still running.
pub(super) fn title_action_required(title: &str) -> bool {
    let status = title.split(" | ").next().map(str::trim);
    matches!(status, Some("[ . ] Action Required" | "[ ! ] Action Required"))
}

/// What a pane's title says of a state. Codex writes it at once, its files a little later.
pub(crate) fn title_state_word(title: &str) -> Option<&'static str> {
    if title_action_required(title) {
        return Some("needs_you");
    }
    title_run_state(title)
}

const TITLE_IDLE_QUIET_MS: u64 = 15_000;
const ORPHAN_ROLLOUT_QUIET_MS: u64 = 10 * 60 * 1000;

pub(super) struct CodexTitleTrack {
    pub(super) born: u64,
    pub(super) thread_id: String,
    pub(super) state: State,
    pub(super) transitioned_to_idle: bool,
    pub(super) last_modified: i128,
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

fn update_title_track<'a>(
    seen: &'a mut HashMap<i32, CodexTitleTrack>,
    proc_info: (i32, u64, u64),
    id: &str,
    kind: &'static str,
) -> &'a mut CodexTitleTrack {
    let (pid, born, now) = proc_info;
    let entry = seen.entry(pid).or_insert_with(|| CodexTitleTrack {
        born,
        thread_id: id.into(),
        state: title_state(kind, now),
        transitioned_to_idle: false,
        last_modified: 0,
    });
    let same_thread = entry.born == born
        && (entry.thread_id == id || entry.thread_id.starts_with(id) || id.starts_with(entry.thread_id.as_str()));
    if !same_thread {
        *entry = CodexTitleTrack {
            born,
            thread_id: id.into(),
            state: title_state(kind, now),
            transitioned_to_idle: false,
            last_modified: 0,
        };
    } else if entry.state.kind != kind {
        entry.transitioned_to_idle = matches!(entry.state.kind, "working" | "needs_you") && kind == "idle";
        entry.state = title_state(kind, now);
    } else if id.len() > entry.thread_id.len() {
        entry.thread_id = id.into();
    }
    entry
}

// A verified Codex title supplies initial state (Ready / Working / Waiting) before
// a rollout exists or when a long turn's start fell out of the 4 MiB tail.
#[cfg(test)]
pub(super) fn codex_initial_state(
    seen: &mut HashMap<i32, CodexTitleTrack>,
    pid: i32,
    born: u64,
    title: &str,
    now: u64,
) -> Option<State> {
    let kind = title_run_state(title)?;
    let id = title_thread(title)?;
    Some(update_title_track(seen, (pid, born, now), id, kind).state.clone())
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

/// Whether the rollout found for a pane is known to be its current thread: the process
/// holds it open and the title names the thread. An open rollout alone is no proof.
/// After `/clear` the process keeps the old rollout open until something is typed into
/// the new thread; only a title that carries the thread id changes at once.
pub(super) fn is_current_thread(path: &Path, exact: Option<&HashSet<PathBuf>>, title: &str) -> bool {
    exact.is_some_and(|open| open.contains(path)) && title_thread(title).is_some()
}

/// What Codex's server last said of a pane's thread, where the files say something else.
pub(super) struct Served {
    kind: &'static str,
    since: u64,
}

/// The server's word is final. The rollout still tells since when, if it agrees.
pub(super) fn apply_served(
    served: &mut HashMap<i32, Served>,
    pid: i32,
    kind: &'static str,
    state: &mut Option<State>,
    now: u64,
) {
    if state.as_ref().is_some_and(|st| st.kind == kind) {
        served.remove(&pid);
        return;
    }
    let since = served.get(&pid).filter(|s| s.kind == kind).map_or(now, |s| s.since);
    served.insert(pid, Served { kind, since });
    *state = Some(State {
        kind,
        since,
        approx: true,
        source: "codex_server",
        session_id: state.take().and_then(|st| st.session_id),
    });
}

fn rollout_modified_ms(found: Option<(&PathBuf, &Log)>) -> Option<u64> {
    found.and_then(|(_, l)| u64::try_from(l.modified / 1_000_000).ok())
}

fn rollout_quiet_ms(found: Option<(&PathBuf, &Log)>, now: u64) -> u64 {
    rollout_modified_ms(found).map_or(u64::MAX, |mtime_ms| now.saturating_sub(mtime_ms))
}

fn apply_title_override(
    st: &mut State,
    (tk, since, transitioned_to_idle): (&'static str, u64, bool),
    found: Option<(&PathBuf, &Log)>,
    now: u64,
) {
    if st.kind == tk {
        return;
    }
    if tk != "idle" || st.kind != "working" {
        st.kind = tk;
        if tk == "needs_you" {
            st.since = st.since.max(since);
            st.source = "codex_title";
        }
        return;
    }
    let quiet = rollout_quiet_ms(found, now);
    if (transitioned_to_idle && quiet >= TITLE_IDLE_QUIET_MS) || quiet >= ORPHAN_ROLLOUT_QUIET_MS {
        st.kind = "idle";
        st.source = "codex_title";
        if let Some(mtime_ms) = rollout_modified_ms(found) {
            st.since = st.since.max(mtime_ms);
        }
    }
}

/// The title is the pane's own: an approval it shows counts, whether or not a rollout is
/// known, and dates from when it was first seen there. `asked` remembers that.
pub(super) fn apply_action_required(
    asked: &mut HashMap<i32, u64>,
    pid: i32,
    title: &str,
    state: &mut Option<State>,
) -> bool {
    if !title_action_required(title) {
        asked.remove(&pid);
        return false;
    }
    let since = *asked.entry(pid).or_insert_with(crate::now_ms);
    let known = state.take();
    *state = Some(State {
        approx: known.as_ref().is_none_or(|st| st.approx),
        session_id: known.and_then(|st| st.session_id),
        ..title_state("needs_you", since)
    });
    true
}

pub(super) fn reconcile_codex_title_state(
    codex_titles: &mut HashMap<i32, CodexTitleTrack>,
    pid: i32,
    title: &str,
    found: Option<(&PathBuf, &Log)>,
    state: &mut Option<State>,
) {
    let now = crate::now_ms();
    let track = title_run_state(title)
        .zip(title_thread(title))
        .zip(procs::bsd_info(pid))
        .map(|((tk, id), info)| {
            let prev_kind = codex_titles.get(&pid).map(|t| t.state.kind);
            let t = update_title_track(codex_titles, (pid, info.start_secs, now), id, tk);
            let just_became_idle =
                matches!(prev_kind, Some("working" | "needs_you")) && tk == "idle" && t.transitioned_to_idle;
            if let Some((_, l)) = found
                && l.modified != t.last_modified
            {
                t.last_modified = l.modified;
                if !just_became_idle {
                    t.transitioned_to_idle = false;
                }
            }
            (tk, t.transitioned_to_idle, t.state.clone())
        });
    if state.is_none() {
        *state = track.map(|(_, _, s)| s);
    } else if let (Some(st), Some((tk, transitioned, seen))) = (state.as_mut(), track) {
        apply_title_override(st, (tk, seen.since, transitioned), found, now);
    }
}
