mod activity;
mod claude_turns;
mod links;
mod parsing;
mod recovery;
mod scan;
mod subagents;
mod timing;
mod turns;

use super::checkpoint::Checkpoint;
use super::log::Log;
use super::parse::timestamp;
use super::{MAX_RECORD, TAIL, UNIT};
use crate::procs::Agent;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::Path;

pub(super) fn event(kind: &str, at: &str) -> Vec<u8> {
    format!("{{\"type\":\"event_msg\",\"timestamp\":\"{at}\",\"payload\":{{\"type\":\"{kind}\"}}}}\n").into_bytes()
}

pub(super) fn feed_json(log: &mut Log, v: Value) {
    log.event(&serde_json::to_vec(&v).unwrap());
}

pub(super) fn claude_user_event(second: &str, text: &str) -> Value {
    json!({
        "type": "user",
        "timestamp": format!("2026-12-02T01:00:{second}Z"),
        "message": { "role": "user", "content": text }
    })
}

pub(super) fn append(path: &Path, bytes: &[u8]) {
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
}

/// Pushes what was written before out of the tail that is read first.
pub(super) fn write_filler(file: &mut File) {
    let filler = format!("{{\"type\":\"tool_result\",\"content\":\"{}\"}}\n", "x".repeat(2000));
    let count = 7 * UNIT as usize / filler.len();
    file.write_all(filler.repeat(count).as_bytes()).unwrap();
}

/// A record of work, of which 16 make a unit.
pub(super) fn work_record() -> String {
    format!(
        "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"reasoning\",\"encrypted_content\":\"{}\"}}}}\n",
        "x".repeat(UNIT as usize / 16)
    )
}

/// A rollout whose current request the reverse search cannot recover: its record
/// is larger than that search's windows overlap by. Only a log that already read
/// it knows it. Followed by one open question.
pub(super) fn rollout_with_a_request_only_a_live_log_can_know(path: &Path) {
    let mut file = File::create(path).unwrap();
    writeln!(
        file,
        "{}",
        json!({"type":"session_meta","payload":{"id":"01a23a4c-0000-7000-8000-000000000001","cwd":"/work"}})
    )
    .unwrap();
    file.write_all(&event("task_started", "2026-12-03T04:43:11Z")).unwrap();
    writeln!(file,"{}",json!({"type":"response_item","timestamp":"2026-12-03T04:43:11Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("keep going {}","x".repeat(2*MAX_RECORD))}]}})).unwrap();
    writeln!(file,"{}",json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","call_id":"open","arguments":json!({"questions":[{"title":"Continue?"}]}).to_string()}})).unwrap();
}

pub(super) fn hours_of_work() -> Vec<u8> {
    let mut bytes = work_record().repeat(100).into_bytes();
    assert!(bytes.len() as u64 > TAIL);
    bytes.extend_from_slice(b"{\"type\":\"response_item\",\"timestamp\":\"2026-12-03T11:07:27Z\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"progress so far\"}]}}\n");
    bytes
}

pub(super) fn assert_turn_in_progress(log: &Log) {
    let start = timestamp("2026-12-03T04:43:11Z").unwrap();
    assert!(
        log.latest_request
            .as_deref()
            .is_some_and(|r| r.starts_with("keep going x")),
        "{:?}",
        log.latest_request.as_deref().map(|r| &r[..r.len().min(20)])
    );
    assert_eq!(log.latest_response.as_deref(), Some("progress so far"));
    let task = log.task.as_ref().unwrap();
    assert_eq!((task.started_at, task.finished_at), (start, None));
    let state = log.state.as_ref().unwrap();
    assert_eq!(
        (state.kind, state.since, state.source),
        ("working", start, "codex_rollout")
    );
    assert_eq!(log.questions.count(), 1);
    assert_eq!(
        (log.agent, log.user, log.cwd.as_str()),
        (Some(Agent::Codex), true, "/work")
    );
}

pub(super) fn saved_checkpoint(log: &Log, path: &Path) -> Checkpoint {
    serde_json::from_slice(&serde_json::to_vec(&log.checkpoint(path, 1).unwrap()).unwrap()).unwrap()
}

pub(super) fn saved_copy(c: &Checkpoint) -> Checkpoint {
    serde_json::from_value(serde_json::to_value(c).unwrap()).unwrap()
}
