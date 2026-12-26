//! What a transcript that is first seen in the middle of a turn said before its tail.

use super::parse::{assistant_response, is_assistant_turn_stop, is_interrupt, is_local_input, timestamp, user_request};
use super::{MAX_RECORD, RECOVER, TAIL};
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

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

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|w| w == needle)
}

/// The first `"type"` in the beginning of a record, its own or that of an object before it.
fn first_type(head: &[u8]) -> Option<&[u8]> {
    const NEEDLE: &[u8] = b"\"type\":";
    let rest = head[find(head, NEEDLE)? + NEEDLE.len()..].trim_ascii_start();
    let rest = rest.strip_prefix(b"\"")?;
    Some(&rest[..rest.iter().position(|&b| b == b'"')?])
}

/// Whether a record is of a kind that says nothing here, told without parsing it.
pub(super) fn is_bloat_record(line: &[u8]) -> bool {
    let head = &line[..line.len().min(256)];
    let Some(kind) = first_type(head) else {
        return false;
    };
    // Claude Code writes an attachment before the type of its record. One of them is a prompt.
    if find(head, b"\"attachment\":{").is_some() {
        return find(head, b"\"queued_command\"").is_none();
    }
    matches!(
        kind,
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
pub(super) fn previous_context(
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
