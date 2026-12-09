use crate::file_state::{State, Task};
use crate::fs_util::{FileStat, LineFramer};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[cfg(test)]
use super::db::summary;
use super::db::{DbCache, Summary};

const TAIL: u64 = 1024 * 1024;
const LINE: usize = 64 * 1024;

#[derive(Default)]
pub(super) struct Log {
    path: PathBuf,
    born: u64,
    inode: u64,
    offset: u64,
    modified: i128,
    framer: LineFramer,
    ready: bool,
    pub(super) id: Option<String>,
    pub(super) sent_at: Option<u64>,
    waiting: HashMap<u64, u64>,
    pub(super) preview_error: Option<String>,
}

fn uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

/// Glog timestamps are local time and omit the year. The process birth time
/// supplies it, including logs spanning New Year's Eve.
pub(super) fn log_time(line: &str, born: u64) -> Option<u64> {
    let b = line.as_bytes();
    if b.len() < 21 || b[5] != b' ' || b[8] != b':' || b[11] != b':' || b[14] != b'.' {
        return None;
    }
    let number = |a: usize, z: usize| std::str::from_utf8(&b[a..z]).ok()?.parse::<i32>().ok();
    let born = libc::time_t::try_from(born).ok()?;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&born, &mut tm) }.is_null() {
        return None;
    }
    let month = number(1, 3)?;
    if month < tm.tm_mon + 1 {
        tm.tm_year += 1;
    }
    tm.tm_mon = month - 1;
    tm.tm_mday = number(3, 5)?;
    tm.tm_hour = number(6, 8)?;
    tm.tm_min = number(9, 11)?;
    tm.tm_sec = number(12, 14)?;
    tm.tm_isdst = -1;
    let seconds = unsafe { libc::mktime(&mut tm) };
    u64::try_from(seconds)
        .ok()?
        .checked_mul(1000)?
        .checked_add(number(15, 18)? as u64)
}

fn agy_task(sent_at: Option<u64>, summary: Option<&Summary>, state: Option<&State>) -> Option<Task> {
    let state = state?;
    let input_at = summary.and_then(|s| s.input_at);
    let start = match (sent_at, input_at) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    match state.kind {
        "working" | "needs_you" => Some(Task {
            started_at: start.unwrap_or(state.since),
            finished_at: None,
        }),
        "idle" if state.source == "agy_summary" => {
            let started_at = start?;
            (state.since >= started_at).then_some(Task {
                started_at,
                finished_at: Some(state.since),
            })
        }
        _ => None,
    }
}

impl Log {
    fn reset_ready(&mut self) {
        self.ready = true;
        self.id = None;
        self.sent_at = None;
        self.waiting.clear();
    }

    fn clear_waiting(&mut self, conv: Option<&str>, step: u64) {
        if conv.is_none_or(|c| self.id.is_none() || self.id.as_deref() == Some(c)) {
            self.waiting.remove(&step);
        }
    }

    fn handle_redraw(&mut self, rest: &str) {
        let id = rest.split_whitespace().next().unwrap_or("");
        if id == "(epoch" {
            self.reset_ready();
        } else if uuid(id) {
            self.select(id);
        }
    }

    fn handle_user_message(&mut self, line: &str, rest: &str) {
        let id = rest.split_whitespace().next().unwrap_or("");
        if uuid(id) {
            self.select(id);
            self.sent_at = log_time(line, self.born);
            self.waiting.clear();
        }
    }

    fn handle_surfacing_step(&mut self, line: &str, step_str: &str) {
        if let Ok(step) = step_str.trim().parse::<u64>() {
            self.waiting
                .insert(step, log_time(line, self.born).unwrap_or(self.born * 1000));
        }
    }

    fn handle_surfacing_confirmation(&mut self, line: &str, rest: &str) {
        if let Some((_, step_str)) = rest.rsplit_once(" at step ") {
            self.handle_surfacing_step(line, step_str);
        }
    }

    fn handle_responding_confirmation(&mut self, rest: &str) {
        let conv = rest.split(',').find_map(|part| part.trim().strip_prefix("convID="));
        let step = rest
            .split(',')
            .find_map(|part| part.trim().strip_prefix("stepIdx="))
            .and_then(|s| s.parse::<u64>().ok());
        if let Some(step) = step {
            self.clear_waiting(conv, step);
        }
    }

    fn handle_tool_confirmation(&mut self, rest: &str) {
        let mut parts = rest.split_whitespace();
        if let (Some(conv), Some("step"), Some(step)) = (parts.next(), parts.next(), parts.next())
            && let Ok(step) = step.parse::<u64>()
        {
            self.clear_waiting(Some(conv), step);
        }
    }

    fn event(&mut self, line: &str) {
        if line.trim_end() == "CLI ready for user input" {
            self.reset_ready();
            return;
        }
        let Some((_, message)) = line.split_once("] ") else {
            return;
        };
        if let Some(rest) = message.strip_prefix("Full redraw completed (RerenderAll) for conversation ") {
            self.handle_redraw(rest);
        } else if let Some(rest) = message.strip_prefix("Forwarding user message to conversation ") {
            self.handle_user_message(line, rest);
        } else if let Some(rest) = message.strip_prefix("Surfacing tool confirmation: ") {
            self.handle_surfacing_confirmation(line, rest);
        } else if let Some(rest) = message.strip_prefix("Surfacing ask_question at step ") {
            self.handle_surfacing_step(line, rest);
        } else if let Some(rest) = message.strip_prefix("Responding to tool confirmation: ") {
            self.handle_responding_confirmation(rest);
        } else if let Some(rest) = message
            .strip_prefix("Tool confirmation for conversation ")
            .or_else(|| message.strip_prefix("AskQuestion response for conversation "))
        {
            self.handle_tool_confirmation(rest);
        }
    }

    fn select(&mut self, id: &str) {
        self.ready = false;
        if self.id.as_deref() != Some(id) {
            self.sent_at = None;
            self.waiting.clear();
            self.id = Some(id.into());
        }
    }

    fn waiting_since(&self) -> Option<u64> {
        self.waiting.values().copied().min()
    }

    fn consume_bytes(&mut self, bytes: &[u8]) {
        let mut framer = std::mem::take(&mut self.framer);
        framer.feed(bytes, LINE, |chunk| {
            if let Ok(line) = std::str::from_utf8(chunk) {
                self.event(line);
            }
        });
        self.framer = framer;
    }

    fn reset_if_changed(&mut self, path: &Path, born: u64, stat: FileStat) -> u64 {
        if self.path != path
            || self.born != born
            || self.inode != stat.inode
            || stat.len < self.offset
            || (stat.len == self.offset && self.modified != stat.modified)
        {
            *self = Self {
                path: path.into(),
                born,
                ..Self::default()
            };
        }
        let start = self.offset.max(stat.len.saturating_sub(TAIL));
        if start > self.offset {
            self.framer.reset_skipping();
            self.ready = false;
            self.id = None;
            self.sent_at = None;
            self.waiting.clear();
        }
        start
    }

    pub(super) fn refresh(&mut self, path: &Path, born: u64) -> std::io::Result<()> {
        let stat = FileStat::from_metadata(&std::fs::metadata(path)?);
        if self.path == path
            && self.born == born
            && self.inode == stat.inode
            && stat.len == self.offset
            && self.modified == stat.modified
        {
            return Ok(());
        }
        let mut file = File::open(path)?;
        let stat = FileStat::from_metadata(&file.metadata()?);
        let start = self.reset_if_changed(path, born, stat);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(stat.len - start).read_to_end(&mut bytes)?;
        self.consume_bytes(&bytes);
        self.offset = start + bytes.len() as u64;
        self.inode = stat.inode;
        self.modified = stat.modified;
        Ok(())
    }

    fn make_state(&self, kind: &'static str, since: u64, source: &'static str) -> State {
        State {
            kind,
            since,
            source,
            approx: true,
            session_id: self.id.clone(),
        }
    }

    fn pending_state(&self, summary: Option<&Summary>) -> Option<State> {
        // A newly submitted request can reach the log before the summary DB.
        // Do not show the previous turn's persisted IDLE during that brief interval,
        // but stop overriding once stale if `agy` never refreshes `last_user_input_time`.
        let sent = self.sent_at?;
        let recent = crate::now_ms().saturating_sub(sent) < 15_000;
        let stale_summary = summary.is_some_and(|s| s.input_at.is_none_or(|at| at.saturating_add(1000) < sent));
        if summary.is_none() || (recent && stale_summary) {
            return Some(match self.waiting_since() {
                Some(at) => self.make_state("needs_you", at, "agy_log"),
                None => self.make_state("working", sent, "agy_log"),
            });
        }
        None
    }

    fn summary_state(&self, summary: &Summary) -> Option<State> {
        let kind = match summary.status.as_str() {
            "" | "CASCADE_RUN_STATUS_IDLE" if !summary.background => "idle",
            "CASCADE_RUN_STATUS_WAITING_FOR_USER" => "needs_you",
            ""
            | "CASCADE_RUN_STATUS_IDLE"
            | "CASCADE_RUN_STATUS_RUNNING"
            | "CASCADE_RUN_STATUS_BUSY"
            | "CASCADE_RUN_STATUS_CANCELING" => {
                if let Some(at) = self.waiting_since() {
                    return Some(self.make_state("needs_you", at, "agy_log"));
                }
                "working"
            }
            _ => return None,
        };
        let since = summary
            .changed_at
            .or_else(|| self.waiting_since())
            .or(self.sent_at)
            .unwrap_or(self.born * 1000);
        Some(self.make_state(kind, since, "agy_summary"))
    }

    fn resolve_state(&self, summary: Option<&Summary>) -> Option<State> {
        self.pending_state(summary).or_else(|| self.summary_state(summary?))
    }

    pub(super) fn state_and_task_cached(
        &self,
        path: Option<&Path>,
        cache: &mut DbCache,
    ) -> (Option<State>, Option<Task>) {
        if self.ready && self.id.is_none() {
            return (Some(self.make_state("idle", self.born * 1000, "agy_log")), None);
        }
        let Some(id) = self.id.as_deref() else {
            return (None, None);
        };
        let Ok(summary) = (match path {
            Some(p) => cache.summary(p, id),
            None => Ok(None),
        }) else {
            return (None, None);
        };
        let state = self.resolve_state(summary.as_ref());
        let task = agy_task(self.sent_at, summary.as_ref(), state.as_ref());
        (state, task)
    }

    #[cfg(test)]
    pub(super) fn state(&self, path: Option<&Path>) -> Option<State> {
        if self.ready && self.id.is_none() {
            return Some(self.make_state("idle", self.born * 1000, "agy_log"));
        }
        let id = self.id.as_deref()?;
        let Ok(summary) = (match path {
            Some(p) => summary(p, id),
            None => Ok(None),
        }) else {
            return None;
        };
        self.resolve_state(summary.as_ref())
    }
}
