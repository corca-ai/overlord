//! Read-only Antigravity CLI state, tied to the log held by the actual TUI PID.
//! Conversation summaries are queried by ID, never selected by cwd or recency.
mod db;
mod log;
mod proto;
pub(crate) mod story;
#[cfg(test)]
mod tests;
mod tool;

use crate::{file_state::Observation, procs};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use self::log::{Log, log_time};
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, Instant};

type OwnerKey = (PathBuf, u64, i32, u64);
const PINNED_LOG_TTL: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Tracker {
    logs: HashMap<i32, Log>,
    db_cache: db::DbCache,
    owners: HashMap<OwnerKey, LogOwnership>,
    pinned_logs: HashMap<(i32, u64), (Instant, PathBuf)>,
}

fn open_cli_logs(pid: i32) -> HashSet<PathBuf> {
    procs::open_files_matching(pid, |p| {
        p.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.starts_with("cli-") && s.ends_with(".log"))
            && p.parent().is_some_and(|p| p.ends_with("log"))
    })
    .into_iter()
    .collect()
}

fn fetch_request_preview(log: &mut Log, cache: &mut db::DbCache, home: Option<&Path>) -> Option<String> {
    let (p, id) = home.zip(log.id.as_deref())?;
    let path = p.join("conversations").join(format!("{id}.db"));
    match cache.latest_request(&path) {
        Ok(text) => {
            log.preview_error = None;
            text
        }
        Err(error) => {
            let error = format!("{}: {error}", path.display());
            if log.preview_error.as_deref() != Some(&error) {
                eprintln!("overlord: agy request preview: {error}");
                log.preview_error = Some(error);
            }
            None
        }
    }
}

fn fetch_response(cache: &mut db::DbCache, home: Option<&Path>, id: Option<&str>, pending: bool) -> Option<String> {
    if pending {
        return None;
    }
    let (p, id) = home.zip(id)?;
    cache
        .latest_response(&p.join("conversations").join(format!("{id}.db")))
        .ok()
        .flatten()
}

fn transcript(home: &Path, id: &str) -> PathBuf {
    home.join("brain")
        .join(id)
        .join(".system_generated/logs/transcript.jsonl")
}

fn fetch_activity(home: Option<&Path>, id: Option<&str>, show: bool) -> Option<String> {
    if !show {
        return None;
    }
    let (p, id) = home.zip(id)?;
    tool::latest_activity(&transcript(p, id))
}

fn fetch_links(cache: &mut db::DbCache, home: Option<&Path>, id: Option<&str>) -> Vec<crate::file_state::RecentLink> {
    let Some((p, id)) = home.zip(id) else {
        return Vec::new();
    };
    let msg_links = cache
        .recent_links(&p.join("conversations").join(format!("{id}.db")))
        .unwrap_or_default();
    let tool_links = tool::recent_tool_links(&transcript(p, id));
    // Older links first, then current-turn links (with message links ahead of tool links).
    let (tool_cur, tool_old): (Vec<_>, Vec<_>) = tool_links.into_iter().partition(|l| l.current_turn);
    let (msg_cur, msg_old): (Vec<_>, Vec<_>) = msg_links.into_iter().partition(|l| l.current_turn);
    let mut merged = Vec::new();
    for batch in [tool_old, msg_old, tool_cur, msg_cur] {
        crate::file_state::links::push_recent(
            &mut merged,
            batch.into_iter().rev(),
            crate::file_state::links::MAX_TRACKED_LINKS,
        );
    }
    merged
}

fn build_observation(log: &mut Log, cache: &mut db::DbCache, home: Option<&Path>) -> Observation {
    let db_path = home.map(|p| p.join("conversation_summaries.db"));
    let latest_request = fetch_request_preview(log, cache, home);
    let (state, task) = log.state_and_task_cached(db_path.as_deref(), cache);
    let show_activity = state
        .as_ref()
        .is_some_and(|s| matches!(s.kind, "working" | "needs_you"));
    let pending = state
        .as_ref()
        .is_some_and(|s| s.kind == "working" && s.source == "agy_log");
    let latest_response = fetch_response(cache, home, log.id.as_deref(), pending);
    let activity = fetch_activity(home, log.id.as_deref(), show_activity);
    let recent_links = fetch_links(cache, home, log.id.as_deref());
    Observation {
        state,
        task,
        latest_request,
        latest_response,
        activity,
        recent_links,
        transcript: home.zip(log.id.as_deref()).map(|(home, id)| transcript(home, id)),
        ..Observation::default()
    }
}

impl Tracker {
    pub fn retain(&mut self, active: impl Iterator<Item = i32>) {
        let active: HashSet<_> = active.collect();
        self.logs.retain(|pid, _| active.contains(pid));
        self.owners.retain(|(_, _, pid, _), _| active.contains(pid));
        self.pinned_logs.retain(|(pid, _), _| active.contains(pid));
        let active_ids: HashSet<_> = self.logs.values().filter_map(|l| l.id.as_deref()).collect();
        self.db_cache.retain(&active_ids);
    }

    /// The files that tell a state: each log, and the summaries with their journal.
    pub fn watched(&self) -> impl Iterator<Item = PathBuf> {
        self.pinned_logs.values().flat_map(|(_, log)| {
            let home = log.parent().and_then(Path::parent).unwrap_or(log);
            let summaries = ["conversation_summaries.db", "conversation_summaries.db-wal"];
            std::iter::once(log.clone()).chain(summaries.map(|name| home.join(name)))
        })
    }

    pub fn observe(&mut self, pid: i32) -> Observation {
        let Some(born) = procs::bsd_info(pid).map(|i| i.start_secs) else {
            return Observation::default();
        };
        let pin_key = (pid, born);
        let pinned = self
            .pinned_logs
            .get(&pin_key)
            .filter(|(at, p)| at.elapsed() < PINNED_LOG_TTL && p.is_file())
            .map(|(_, p)| p.clone());
        let path = match pinned {
            Some(p) => p,
            None => {
                let paths = open_cli_logs(pid);
                let Some(found) = owned_log(&paths, pid, born, &mut self.owners) else {
                    self.logs.remove(&pid);
                    self.pinned_logs.remove(&pin_key);
                    return Observation::default();
                };
                self.pinned_logs.insert(pin_key, (Instant::now(), found.clone()));
                found
            }
        };
        let log = self.logs.entry(pid).or_default();
        if log.refresh(&path, born).is_err() {
            self.logs.remove(&pid);
            self.pinned_logs.remove(&pin_key);
            return Observation::default();
        }
        let home = path.parent().and_then(Path::parent);
        build_observation(log, &mut self.db_cache, home)
    }
}

#[derive(Clone, Copy)]
enum LogOwnership {
    Matched,
    Foreign,
    Unknown,
}

fn inspect_log_owner(path: &Path, pid: i32, born: u64) -> Option<LogOwnership> {
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(8192).read_to_end(&mut bytes).ok()?;
    let mut identified = false;
    for line in String::from_utf8_lossy(&bytes).lines() {
        let Some(rest) = line
            .split_once("] ")
            .and_then(|(_, message)| message.strip_prefix("Starting language server process with pid "))
        else {
            continue;
        };
        let Ok(owner) = rest.trim().parse::<i32>() else {
            continue;
        };
        identified = true;
        if owner == pid && log_time(line, born).is_some_and(|at| at.abs_diff(born * 1000) <= 30_000) {
            return Some(LogOwnership::Matched);
        }
    }
    Some(if identified {
        LogOwnership::Foreign
    } else {
        LogOwnership::Unknown
    })
}

fn cached_ownership(
    path: &Path,
    pid: i32,
    born: u64,
    cache: &mut HashMap<OwnerKey, LogOwnership>,
) -> Option<LogOwnership> {
    let inode = std::fs::metadata(path).ok()?.ino();
    let key = (path.to_path_buf(), inode, pid, born);
    if let Some(&own) = cache.get(&key) {
        return Some(own);
    }
    let own = inspect_log_owner(path, pid, born)?;
    if !matches!(own, LogOwnership::Unknown) {
        cache.insert(key, own);
    }
    Some(own)
}

// agy watches its configuration directory and can hold other CLI logs open for
// reading. An open file alone does not establish ownership. Native startup
// records identify the language-server PID and its birth time unambiguously.
fn owned_log(
    paths: &HashSet<PathBuf>,
    pid: i32,
    born: u64,
    cache: &mut HashMap<OwnerKey, LogOwnership>,
) -> Option<PathBuf> {
    let mut matched = Vec::new();
    let mut unknown = Vec::new();
    for path in paths {
        match cached_ownership(path, pid, born, cache) {
            Some(LogOwnership::Matched) => matched.push(path.clone()),
            Some(LogOwnership::Unknown) => unknown.push(path.clone()),
            Some(LogOwnership::Foreign) | None => {}
        }
    }
    if matched.len() == 1 {
        return matched.pop();
    }
    if matched.is_empty() && paths.len() == 1 && unknown.len() == 1 {
        return unknown.pop();
    }
    None
}
