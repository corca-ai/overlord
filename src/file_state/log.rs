use super::activity::{ActivityUpdate, extract_activity, is_generic_activity};
use super::links::{MAX_TRACKED_LINKS, extract_from_event_tools, extract_from_text, push_recent};
use super::parse::{
    assistant_raw_text, assistant_response, is_assistant_turn_stop, is_interrupt, is_local_input, timestamp,
    user_request,
};
use super::sessions::is_rollout;
use super::{CHUNK, LIVE_RECORD, MAX_RECORD, RECOVER, RecentLink, State, TAIL, Task};
use crate::fs_util::{FileStat, LineFramer};
use crate::procs::Agent;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Default)]
pub(super) struct Log {
    pub(super) inode: u64,
    pub(super) offset: u64,
    pub(super) modified: i128,
    pub(super) framer: LineFramer,
    pub(super) cwd: String,
    pub(super) session_id: Option<String>,
    pub(super) user: bool,
    pub(super) agent: Option<Agent>,
    pub(super) latest_request: Option<String>,
    pub(super) latest_response: Option<String>,
    pub(super) activity: Option<String>,
    pub(super) state: Option<State>,
    pub(super) task: Option<Task>,
    pub(super) last_stop_error: bool,
    /// When the latest record of Claude Code's main chain ended a turn: its final answer
    /// or an interrupt. Any later record of that chain clears it.
    pub(super) turn_ended: Option<u64>,
    pub(super) turn_id: Option<String>,
    pub(super) questions: crate::questions::Questions,
    pub(super) recent_links: Vec<RecentLink>,
}

impl Log {
    fn apply_activity_update(&mut self, update: Option<ActivityUpdate>) {
        match update {
            Some(ActivityUpdate::Strong(a)) => self.activity = Some(a),
            Some(ActivityUpdate::Fallback(a)) if self.activity.as_deref().is_none_or(is_generic_activity) => {
                self.activity = Some(a);
            }
            Some(ActivityUpdate::Fallback(_)) | None => {}
        }
    }

    fn handle_user_request(&mut self, v: &Value, at: Option<u64>) {
        let Some(request) = user_request(v) else {
            return;
        };
        self.latest_request = Some(request);
        self.latest_response = None;
        for link in &mut self.recent_links {
            link.current_turn = false;
        }
        if matches!(v["type"].as_str(), Some("user" | "message")) && !is_local_input(v) {
            self.activity = Some("Thinking…".into());
            self.last_stop_error = false;
            if let Some(at) = at {
                self.task = Some(Task {
                    started_at: at,
                    finished_at: None,
                });
            }
        }
    }

    fn handle_turn_end(&mut self, v: &Value, at: Option<u64>) {
        if v["isSidechain"] == true {
            return;
        }
        if v["type"] == "system" && v["subtype"] == "turn_duration" {
            self.activity = None;
            if let Some((at, duration)) = at.zip(v["durationMs"].as_u64())
                && duration <= at
                && self.task.as_ref().is_none_or(|t| at >= t.started_at)
            {
                self.task = Some(Task {
                    started_at: at - duration,
                    finished_at: Some(at),
                });
            }
            return;
        }
        if is_assistant_turn_stop(v) || is_interrupt(v) {
            self.activity = None;
            self.last_stop_error =
                v["type"] == "message" && v["message"]["role"] == "assistant" && v["message"]["stopReason"] == "error";
            if let (Some(task), Some(at)) = (&mut self.task, at) {
                task.finish(at);
            }
        }
    }

    fn handle_claude_turn(&mut self, v: &Value, at: Option<u64>) {
        let on_main_chain = matches!(v["type"].as_str(), Some("user" | "assistant")) && v["isSidechain"] != true;
        // A command typed at the prompt and its output are no turn of the agent's.
        if !on_main_chain || (is_local_input(v) && !is_interrupt(v)) {
            return;
        }
        self.turn_ended = at.filter(|_| is_interrupt(v) || is_final_answer(v));
    }

    fn handle_session_header(&mut self, v: &Value, p: &Value) {
        if self.agent.is_some() {
            return;
        }
        // A forked rollout (every Codex sub-agent) repeats its parent's header after
        // its own. Only the first header identifies this file.
        if v["type"] == "session_meta" {
            self.agent = Some(Agent::Codex);
            self.cwd = p["cwd"].as_str().unwrap_or("").into();
            self.session_id = p["id"].as_str().map(String::from);
            self.user = !p["source"].is_object() && p["thread_source"].as_str().is_none_or(|s| s == "user");
        } else if v["type"] == "session" {
            self.agent = Some(Agent::Pi);
            self.user = true;
            self.cwd = v["cwd"].as_str().unwrap_or("").into();
            self.session_id = v["id"].as_str().map(String::from);
        }
    }

    fn handle_task_started(&mut self, at: u64, id: Option<String>) {
        let new_turn = id.is_some() && id != self.turn_id;
        if new_turn || self.task.as_ref().is_none_or(|t| t.finished_at.is_some()) {
            self.task = Some(Task {
                started_at: at,
                finished_at: None,
            });
        }
        if new_turn || self.activity.is_none() {
            self.activity = Some("Thinking…".into());
        }
        self.turn_id = id;
    }

    fn handle_event_msg(&mut self, p: &Value, at: Option<u64>) {
        let kind = match p["type"].as_str() {
            Some("task_started") => "working",
            Some("task_complete" | "turn_aborted") => "idle",
            _ => return,
        };
        let Some(at) = at else { return };
        let id = p["turn_id"].as_str().map(String::from);
        if kind == "working" {
            self.handle_task_started(at, id);
        } else {
            if id.is_some() && self.turn_id.is_some() && id != self.turn_id {
                return;
            }
            self.activity = None;
            if let Some(task) = &mut self.task {
                task.finish(at);
            }
        }
        if self.state.as_ref().is_none_or(|s| s.kind != kind) {
            self.state = Some(State {
                kind,
                since: at,
                approx: true,
                source: "codex_rollout",
                session_id: self.session_id.clone(),
            });
        }
    }

    fn handle_system_event(&mut self, v: &Value, at: Option<u64>) {
        if v["type"] != "system" || v["isSidechain"] == true {
            return;
        }
        match v["subtype"].as_str() {
            Some("scheduled_task_fire") => {
                self.latest_response = None;
                for link in &mut self.recent_links {
                    link.current_turn = false;
                }
                self.activity = Some("Thinking…".into());
                self.last_stop_error = false;
                if let Some(at) = at {
                    self.task = Some(Task {
                        started_at: at,
                        finished_at: None,
                    });
                }
            }
            Some("away_summary") if self.latest_response.is_none() => {
                self.latest_response = v["content"].as_str().and_then(super::parse::request_prefix);
            }
            _ => {}
        }
    }

    pub(super) fn event(&mut self, line: &[u8]) {
        if is_bloat_record(line) {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        self.questions.observe(&v);
        if let Some(raw) = assistant_raw_text(&v, true) {
            push_recent(&mut self.recent_links, extract_from_text(&raw), MAX_TRACKED_LINKS);
        }
        if v["isSidechain"] != true && v["isMeta"] != true {
            push_recent(&mut self.recent_links, extract_from_event_tools(&v), MAX_TRACKED_LINKS);
        }
        if let Some(response) = assistant_response(&v) {
            self.latest_response = Some(response);
        }
        self.apply_activity_update(extract_activity(&v));
        let at = v["timestamp"]
            .as_str()
            .and_then(timestamp)
            .or_else(|| v["timestamp"].as_u64());
        self.handle_user_request(&v, at);
        self.handle_system_event(&v, at);
        self.handle_turn_end(&v, at);
        self.handle_claude_turn(&v, at);
        let p = &v["payload"];
        self.handle_session_header(&v, p);
        if v["type"] == "event_msg" {
            self.handle_event_msg(p, at);
        }
    }

    pub(super) fn feed(&mut self, bytes: &[u8]) {
        let mut framer = std::mem::take(&mut self.framer);
        framer.feed(bytes, LIVE_RECORD, |line| self.event(line));
        self.framer = framer;
    }

    fn init_from_file(&mut self, f: &mut File, inode: u64, len: u64) -> std::io::Result<()> {
        self.inode = inode;
        // Metadata is always at the beginning, even when the status tail is bounded.
        let mut first = Vec::new();
        BufReader::new(f.take(MAX_RECORD as u64)).read_until(b'\n', &mut first)?;
        // A Claude transcript can begin with an old user request. It is not
        // the current task when the middle of a large file is skipped.
        if serde_json::from_slice::<Value>(&first)
            .ok()
            .is_some_and(|v| matches!(v["type"].as_str(), Some("session_meta" | "session")))
        {
            self.event(&first);
        }
        self.offset = len.saturating_sub(TAIL);
        if self.offset > 0 {
            self.framer.reset_skipping(); // discard partial first record in the tail
        }
        Ok(())
    }

    fn reset_stale_tail(&mut self, len: u64) {
        // Too far behind to read through. What was known is stale: start over
        // from the tail rather than show the state of a turn long finished.
        self.state = None;
        self.task = None;
        self.last_stop_error = false;
        self.turn_ended = None;
        self.turn_id = None;
        self.latest_request = None;
        self.latest_response = None;
        self.activity = None;
        self.questions = crate::questions::Questions::default();
        self.recent_links.clear();
        self.framer.reset_skipping();
        self.offset = len - TAIL;
    }

    fn read_forward(&mut self, f: &mut File, len: u64, single_chunk: bool) -> std::io::Result<Vec<u8>> {
        f.seek(SeekFrom::Start(self.offset))?;
        let chunk_cap = if single_chunk { TAIL } else { CHUNK as u64 };
        // All at once: a buffer that grows is copied, and takes twice as much.
        let mut bytes = Vec::with_capacity(len.saturating_sub(self.offset).min(chunk_cap) as usize);
        loop {
            let want = len.saturating_sub(self.offset).min(chunk_cap);
            bytes.clear();
            (&mut *f).take(want).read_to_end(&mut bytes)?;
            self.feed(&bytes);
            self.offset += bytes.len() as u64;
            if bytes.is_empty() || self.offset >= len || single_chunk {
                break;
            }
        }
        Ok(bytes)
    }

    fn clone_identity(&self) -> Self {
        Self {
            agent: self.agent,
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            user: self.user,
            ..Self::default()
        }
    }

    fn recover_earlier_context(
        &mut self,
        f: &mut File,
        len: u64,
        tail_start: u64,
        tail_bytes: &[u8],
    ) -> std::io::Result<()> {
        let records = previous_context(
            f,
            len,
            self.latest_request.is_some(),
            self.task.is_some(),
            self.latest_response.is_some() || self.latest_request.is_some(),
        )?;
        let mut recovered = self.clone_identity();
        for line in records.iter().rev() {
            recovered.event(line);
        }
        if tail_start > 0 {
            recovered.framer.reset_skipping();
        }
        recovered.feed(tail_bytes);
        self.latest_request = recovered.latest_request;
        self.state = recovered.state;
        self.latest_response = recovered.latest_response;
        self.task = recovered.task;
        self.last_stop_error = recovered.last_stop_error;
        self.turn_ended = recovered.turn_ended;
        self.turn_id = recovered.turn_id;
        Ok(())
    }

    fn is_unchanged(&self, stat: FileStat) -> bool {
        self.inode != 0 && self.inode == stat.inode && stat.len == self.offset && stat.modified == self.modified
    }

    fn finish_initial_recovery(
        &mut self,
        f: &mut File,
        path: &Path,
        len: u64,
        tail: (u64, &[u8]),
    ) -> std::io::Result<()> {
        if (self.latest_request.is_none() || self.task.is_none()) && len > TAIL {
            self.recover_earlier_context(f, len, tail.0, tail.1)?;
        }
        // Only Codex rollouts carry questions; the 32 MiB scan is wasted on other transcripts.
        if len > TAIL && is_rollout(path) {
            self.questions = crate::questions::Questions::from_history(f, len)?;
        }
        Ok(())
    }

    pub(super) fn refresh(&mut self, path: &Path) -> std::io::Result<()> {
        if self.is_unchanged(FileStat::from_metadata(&std::fs::metadata(path)?)) {
            return Ok(());
        }
        let mut f = File::open(path)?;
        let stat = FileStat::from_metadata(&f.metadata()?);
        if self.inode != stat.inode
            || stat.len < self.offset
            || (stat.len == self.offset && stat.modified != self.modified)
        {
            *self = Self::default();
        }
        let initial = self.inode == 0;
        let mut search_earlier = initial;
        if initial {
            self.init_from_file(&mut f, stat.inode, stat.len)?;
        } else if stat.len.saturating_sub(self.offset) > RECOVER {
            self.reset_stale_tail(stat.len);
            search_earlier = true;
        }
        let tail_start = self.offset;
        let bytes = self.read_forward(&mut f, stat.len, search_earlier)?;
        self.modified = stat.modified;
        if search_earlier {
            self.finish_initial_recovery(&mut f, path, stat.len, (tail_start, &bytes))?;
        }
        Ok(())
    }
}

struct ContextNeeds {
    have_request: bool,
    have_start: bool,
    have_response: bool,
}

impl ContextNeeds {
    fn done(&self) -> bool {
        self.have_request && self.have_start && self.have_response
    }
}

/// The record that closes a Claude turn. A thinking block is written as a record of its
/// own, with the stop reason of the answer that follows it.
pub(super) fn is_final_answer(v: &Value) -> bool {
    let answered = |blocks: &Vec<Value>| blocks.iter().any(|b| b["type"] != "thinking");
    is_assistant_turn_stop(v) && v["message"]["content"].as_array().is_none_or(answered)
}

fn is_codex_lifecycle(v: &Value) -> bool {
    v["type"] == "event_msg"
        && matches!(
            v["payload"]["type"].as_str(),
            Some("task_started" | "task_complete" | "turn_aborted")
        )
}

fn is_claude_or_pi_end(v: &Value) -> bool {
    if v["isSidechain"] == true && v["type"] != "message" {
        return false;
    }
    is_assistant_turn_stop(v) || (v["type"] == "system" && v["subtype"] == "turn_duration") || is_interrupt(v)
}

fn is_bloat_record(line: &[u8]) -> bool {
    const NEEDLE: &[u8] = b"\"type\":";
    let head = &line[..line.len().min(256)];
    let Some(pos) = head.windows(NEEDLE.len()).position(|w| w == NEEDLE) else {
        return false;
    };
    let mut rest = &head[pos + NEEDLE.len()..];
    while rest.first().is_some_and(u8::is_ascii_whitespace) {
        rest = &rest[1..];
    }
    let Some(rest) = rest.strip_prefix(b"\"") else {
        return false;
    };
    let Some(end) = rest.iter().position(|&b| b == b'"') else {
        return false;
    };
    matches!(
        &rest[..end],
        b"api-request"
            | b"api-request-blob"
            | b"api-request-route"
            | b"api-request-shape"
            | b"data-flow-records"
            | b"attachment"
            | b"file-history-snapshot"
            | b"file-history-delta"
            | b"token_usage_record"
            | b"world_state"
    )
}

fn inspect_context_line(line: &[u8], needs: &mut ContextNeeds, found: &mut Vec<Vec<u8>>) {
    if is_bloat_record(line) {
        return;
    }
    let Ok(v) = serde_json::from_slice::<Value>(line) else {
        return;
    };
    let request = user_request(&v).is_some();
    let response = assistant_response(&v).is_some();
    let timed = v["timestamp"].as_str().and_then(timestamp).is_some() || v["timestamp"].as_u64().is_some();
    let codex = is_codex_lifecycle(&v);
    if request || response || (timed && (codex || is_claude_or_pi_end(&v))) {
        found.push(line.to_vec());
    }
    needs.have_request |= request;
    needs.have_response |= response;
    needs.have_start |= timed
        && ((v["payload"]["type"] == "task_started" && codex)
            || (request && matches!(v["type"].as_str(), Some("user" | "message")) && !is_local_input(&v)));
}

fn scan_window(
    bytes: &[u8],
    start: u64,
    seen: &mut HashSet<u64>,
    needs: &mut ContextNeeds,
    found: &mut Vec<Vec<u8>>,
) -> bool {
    let mut lines = Vec::new();
    let mut offset = start;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        lines.push((offset, line));
        offset += line.len() as u64;
    }
    for (i, (offset, line)) in lines.iter().enumerate().rev() {
        if (i == 0 && start > 0) || line.last() != Some(&b'\n') || line.len() > MAX_RECORD || !seen.insert(*offset) {
            continue;
        }
        inspect_context_line(line, needs, found);
        if needs.done() {
            return true;
        }
    }
    false
}

// Reverse search with overlapping windows for a transcript first seen mid-turn,
// bounded even for huge transcripts.
fn previous_context(
    f: &mut File,
    len: u64,
    have_request: bool,
    have_start: bool,
    have_response: bool,
) -> std::io::Result<Vec<Vec<u8>>> {
    let floor = len.saturating_sub(RECOVER);
    let mut end = len.saturating_sub(TAIL).saturating_add(MAX_RECORD as u64).min(len);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut needs = ContextNeeds {
        have_request,
        have_start,
        have_response,
    };
    if needs.done() {
        return Ok(found);
    }
    loop {
        let start = end.saturating_sub(TAIL).max(floor);
        f.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::with_capacity((end - start) as usize);
        (&mut *f).take(end - start).read_to_end(&mut bytes)?;
        if scan_window(&bytes, start, &mut seen, &mut needs, &mut found) || start == floor {
            return Ok(found);
        }
        end = start + MAX_RECORD as u64;
    }
}
