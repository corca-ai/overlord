use super::{
    append, assert_turn_in_progress, event, hours_of_work, rollout_with_a_request_only_a_live_log_can_know,
    saved_checkpoint, saved_copy, write_filler,
};
use crate::file_state::log::Log;
use crate::file_state::parse::timestamp;
use crate::file_state::{CHECKPOINT_VERSION, KEEP_UNUSED, SAVE_EVERY, Tracker};
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;
use std::path::Path;

#[test]
fn a_long_task_recovers_its_start_and_duration_after_restart() {
    let path = std::env::temp_dir().join(format!("overlord-task-time-{}", std::process::id()));
    let mut file = File::create(&path).unwrap();
    file.write_all(b"{\"type\":\"session_meta\",\"payload\":{\"cwd\":\"/test\",\"source\":\"cli\"}}\n")
        .unwrap();
    file.write_all(&event("task_started", "2026-12-02T01:00:00Z")).unwrap();
    file.write_all(b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"long request\"}}\n")
        .unwrap();
    write_filler(&mut file, 3600);
    drop(file);
    let mut running = Log::default();
    running.refresh(&path).unwrap();
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let t = running.task.as_ref().unwrap();
    assert_eq!((t.started_at, t.finished_at), (start, None));
    append(&path, &event("task_complete", "2026-12-02T01:10:00Z"));
    let mut restarted = Log::default();
    restarted.refresh(&path).unwrap();
    let task = restarted.task.as_ref().unwrap();
    assert_eq!((task.started_at, task.finished_at), (start, Some(start + 600_000)));
    assert_eq!(restarted.latest_request.as_deref(), Some("long request"));
    std::fs::write(&path, b"{\"type\":\"session_meta\",\"payload\":{}}\n").unwrap();
    restarted.refresh(&path).unwrap();
    assert!(restarted.task.is_none());
    std::fs::remove_file(path).unwrap();
}

fn write_claude_two_requests(path: &Path) {
    let mut file = File::create(path).unwrap();
    for (at, text) in [
        ("2026-12-02T01:00:00Z", "first request"),
        ("2026-12-02T01:10:00Z", "current request"),
    ] {
        writeln!(
            file,
            "{}",
            json!({"type":"user","timestamp":at,"message":{"role":"user","content":text}})
        )
        .unwrap();
    }
    write_filler(&mut file, 3600);
}

#[test]
fn a_large_claude_transcript_uses_the_latest_request_not_its_first_line() {
    let path = std::env::temp_dir().join(format!("overlord-claude-task-{}", std::process::id()));
    write_claude_two_requests(&path);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    let start = timestamp("2026-12-02T01:10:00Z").unwrap();
    let t = log.task.as_ref().unwrap();
    assert_eq!((t.started_at, t.finished_at), (start, None));
    assert_eq!(log.latest_request.as_deref(), Some("current request"));
    let end = format!(
        "{}\n",
        json!({"type":"assistant","timestamp":"2026-12-02T01:20:00Z","message":{"stop_reason":"end_turn"}})
    );
    append(&path, end.as_bytes());
    let mut restarted = Log::default();
    restarted.refresh(&path).unwrap();
    let rt = restarted.task.as_ref().unwrap();
    assert_eq!((rt.started_at, rt.finished_at), (start, Some(start + 600_000)));
    assert_eq!(restarted.turn_ended, Some(start + 600_000));
    std::fs::remove_file(path).unwrap();
}

fn write_hours_rollout(path: &Path) {
    let mut file = File::create(path).unwrap();
    file.write_all(&event("task_started", "2026-12-02T01:00:00Z")).unwrap();
    writeln!(file, "{}", json!({"type":"response_item","timestamp":"2026-12-02T01:00:00Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"an earlier request"}]}})).unwrap();
    file.write_all(&event("task_complete", "2026-12-02T01:05:00Z")).unwrap();
    file.write_all(&event("task_started", "2026-12-03T04:43:11Z")).unwrap();
    writeln!(file, "{}", json!({"type":"response_item","timestamp":"2026-12-03T04:43:11Z","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"keep going until it is done"}]}})).unwrap();
    let filler = format!(
        "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"reasoning\",\"encrypted_content\":\"{}\"}}}}\n",
        "x".repeat(64 * 1024)
    );
    for _ in 0..560 {
        file.write_all(filler.as_bytes()).unwrap();
    }
    writeln!(file, "{}", json!({"type":"response_item","timestamp":"2026-12-03T11:07:27Z","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"progress so far"}]}})).unwrap();
}

#[test]
fn a_turn_that_has_run_for_hours_keeps_its_request_after_restart() {
    let path = std::env::temp_dir().join(format!("rollout-overlord-hours-{}.jsonl", std::process::id()));
    write_hours_rollout(&path);
    assert!(std::fs::metadata(&path).unwrap().len() > 34 * 1024 * 1024);
    let mut restarted = Log::default();
    restarted.refresh(&path).unwrap();
    assert_eq!(restarted.latest_request.as_deref(), Some("keep going until it is done"));
    assert_eq!(restarted.latest_response.as_deref(), Some("progress so far"));
    let start = timestamp("2026-12-03T04:43:11Z").unwrap();
    let task = restarted.task.as_ref().unwrap();
    assert_eq!((task.started_at, task.finished_at), (start, None));
    let state = restarted.state.as_ref().unwrap();
    assert_eq!((state.kind, state.since), ("working", start));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_log_left_unread_for_hours_reads_on_instead_of_starting_over() {
    let path = std::env::temp_dir().join(format!("rollout-overlord-unread-{}.jsonl", std::process::id()));
    rollout_with_a_request_only_a_live_log_can_know(&path);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    assert!(log.latest_request.is_some());
    append(&path, &hours_of_work());
    log.refresh(&path).unwrap();
    assert_turn_in_progress(&log);
    assert_eq!(log.offset, std::fs::metadata(&path).unwrap().len());
    std::fs::remove_file(path).unwrap();
}

fn verify_torn_checkpoint_resume(restarted: &mut Log, path: &Path) {
    let answer = br#"{"type":"event_msg","timestamp":"2026-12-03T11:30:00Z","payload":{"type":"task_complete"}}"#;
    append(path, &answer[..40]);
    restarted.refresh(path).unwrap();
    assert_eq!(restarted.framer.partial_len(), 40);
    let torn = saved_checkpoint(restarted, path);
    assert_eq!(torn.partial, 40);
    append(path, &answer[40..]);
    append(path, b"\n");
    let mut resumed = Log::restore(torn).unwrap();
    assert_eq!(resumed.offset, restarted.offset - 40);
    resumed.refresh(path).unwrap();
    assert_eq!(resumed.state.as_ref().unwrap().kind, "idle");
    assert_eq!(
        resumed.task.as_ref().unwrap().finished_at,
        timestamp("2026-12-03T11:30:00Z")
    );
    assert!(
        resumed
            .latest_request
            .as_deref()
            .is_some_and(|r| r.starts_with("keep going"))
    );
}

#[test]
fn a_checkpoint_restores_a_log_across_restart_and_torn_record() {
    let path = std::env::temp_dir().join(format!(
        "rollout-overlord-checkpoint-restore-{}.jsonl",
        std::process::id()
    ));
    rollout_with_a_request_only_a_live_log_can_know(&path);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    let before = saved_checkpoint(&log, &path);
    append(&path, &hours_of_work());
    let mut restarted = Log::restore(before).unwrap();
    assert_eq!(restarted.offset, log.offset);
    restarted.refresh(&path).unwrap();
    assert_turn_in_progress(&restarted);
    verify_torn_checkpoint_resume(&mut restarted, &path);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_checkpoint_is_refused_for_any_other_file() {
    let path = std::env::temp_dir().join(format!(
        "rollout-overlord-checkpoint-refuse-{}.jsonl",
        std::process::id()
    ));
    rollout_with_a_request_only_a_live_log_can_know(&path);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    let current = saved_checkpoint(&log, &path);
    let mut bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
    assert!(Log::restore(saved_copy(&current)).is_none(), "shorter");
    bytes[10] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(Log::restore(saved_copy(&current)).is_none(), "head changed");
    bytes[10] ^= 1;
    let seam = bytes.len() - 5;
    bytes[seam] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(Log::restore(saved_copy(&current)).is_none(), "seam changed");
    bytes[seam] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(Log::restore(saved_copy(&current)).is_some());
    std::fs::remove_file(&path).unwrap();
    assert!(Log::restore(current).is_none(), "gone");
}

fn verify_checkpoint_retention_and_junk(store: &Path, path: &Path, written: &[u8]) {
    std::fs::write(store, written).unwrap();
    let mut second = Tracker::persistent(store.to_path_buf());
    second.load();
    let mut log = second.checkpoints.remove(path).and_then(Log::restore).unwrap();
    log.refresh(path).unwrap();
    assert_turn_in_progress(&log);
    let mut third = Tracker::persistent(store.to_path_buf());
    third.load();
    third.save(SAVE_EVERY + KEEP_UNUSED - 1);
    assert!(third.checkpoints.contains_key(path));
    third.save(SAVE_EVERY + KEEP_UNUSED + SAVE_EVERY);
    assert!(third.checkpoints.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(store).unwrap()).unwrap(),
        json!({"version":CHECKPOINT_VERSION,"logs":[]})
    );
    for junk in [
        &b"not json"[..],
        br#"{"version":999,"logs":[{"path":"/x"}]}"#,
        br#"{"version":1,"logs":[{"path":"/x"}]}"#,
    ] {
        std::fs::write(store, junk).unwrap();
        let mut tracker = Tracker::persistent(store.to_path_buf());
        tracker.load();
        assert!(tracker.checkpoints.is_empty());
    }
}

#[test]
fn checkpoints_are_kept_between_runs_and_dropped_when_unused() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("overlord-checkpoints-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (store, path) = (dir.join("transcripts.json"), dir.join("rollout-kept.jsonl"));
    rollout_with_a_request_only_a_live_log_can_know(&path);
    let mut first = Tracker::persistent(store.clone());
    first.logs.entry(path.clone()).or_default().refresh(&path).unwrap();
    first.save(SAVE_EVERY);
    assert_eq!(std::fs::metadata(&store).unwrap().permissions().mode() & 0o777, 0o600);
    let written = std::fs::read(&store).unwrap();
    append(&path, &hours_of_work());
    first.logs.get_mut(&path).unwrap().refresh(&path).unwrap();
    first.save(SAVE_EVERY + 2_000);
    assert_eq!(std::fs::read(&store).unwrap(), written, "too soon");
    std::fs::remove_file(&store).unwrap();
    first.save(SAVE_EVERY * 2);
    assert_ne!(std::fs::read(&store).unwrap(), written);
    std::fs::remove_file(&store).unwrap();
    first.save(SAVE_EVERY * 3);
    assert!(!store.exists(), "unchanged checkpoints are not rewritten");
    verify_checkpoint_retention_and_junk(&store, &path, &written);
    std::fs::remove_dir_all(dir).unwrap();
}

fn write_pending_question_rollout(path: &Path) {
    let mut file = File::create(path).unwrap();
    file.write_all(&event("task_started", "2026-12-02T01:00:00Z")).unwrap();
    writeln!(file, "{}", json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","call_id":"pending","arguments":json!({"questions":[{"title":"Continue?"}]}).to_string()}})).unwrap();
    writeln!(
        file,
        "{}",
        json!({"type":"event_msg","payload":{"type":"user_message","message":"original request"}})
    )
    .unwrap();
    write_filler(&mut file, 3600);
}

fn question_reply_line() -> String {
    let item_id = json!(["request_user_input_async", "pending", 0]).to_string();
    let body = json!([{"answer": "사용자 답변", "questionItemId": item_id}]);
    let reply = format!("<send_user_message_question_reply>{body}</send_user_message_question_reply>");
    let rec = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":reply}]}});
    format!("{rec}\n")
}

#[test]
fn pending_questions_survive_a_long_tail_restart_and_partial_reply() {
    let path = std::env::temp_dir().join(format!("rollout-overlord-questions-{}.jsonl", std::process::id()));
    write_pending_question_rollout(&path);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    assert_eq!(log.questions.count(), 1);
    let line = question_reply_line();
    append(&path, &line.as_bytes()[..25]);
    log.refresh(&path).unwrap();
    assert_eq!(log.questions.count(), 1);
    append(&path, &line.as_bytes()[25..]);
    log.refresh(&path).unwrap();
    assert_eq!(
        (log.questions.count(), log.latest_request.as_deref()),
        (0, Some("사용자 답변"))
    );
    assert_eq!(log.state.as_ref().unwrap().kind, "working");
    let mut restarted = Log::default();
    restarted.refresh(&path).unwrap();
    assert_eq!(
        (restarted.questions.count(), restarted.latest_request.as_deref()),
        (0, Some("사용자 답변"))
    );
    std::fs::remove_file(path).unwrap();
}

fn user_message_row(s: &str) -> String {
    format!(
        "{}\n",
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":s}]}})
    )
}

#[test]
fn requests_before_state_tail_survive_restart_partial_append_and_truncation() {
    let path = std::env::temp_dir().join(format!("overlord-request-{}", std::process::id()));
    let mut f = File::create(&path).unwrap();
    f.write_all(user_message_row("first request").as_bytes()).unwrap();
    let filler = format!(
        "{}\n",
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":"x".repeat(2000)}})
    );
    for _ in 0..3600 {
        f.write_all(filler.as_bytes()).unwrap();
    }
    drop(f);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    assert_eq!(log.latest_request.as_deref(), Some("first request"));
    let next = user_message_row("last request");
    append(&path, &next.as_bytes()[..20]);
    log.refresh(&path).unwrap();
    assert_eq!(log.latest_request.as_deref(), Some("first request"));
    append(&path, &next.as_bytes()[20..]);
    log.refresh(&path).unwrap();
    assert_eq!(log.latest_request.as_deref(), Some("last request"));
    std::fs::write(&path, filler).unwrap();
    log.refresh(&path).unwrap();
    assert!(log.latest_request.is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn pi_error_stop_reason_survives_checkpoint_restore() {
    let path = std::env::temp_dir().join(format!("overlord-pi-err-cp-{}.jsonl", std::process::id()));
    let mut f = File::create(&path).unwrap();
    writeln!(f, "{}", json!({"type":"session","id":"pi-1","cwd":"/tmp/p"})).unwrap();
    writeln!(
        f,
        "{}",
        json!({"type":"message","timestamp":"2026-12-02T01:00:00Z","message":{"role":"user","content":"run"}})
    )
    .unwrap();
    writeln!(
        f,
        "{}",
        json!({"type":"message","timestamp":"2026-12-02T01:00:05Z","message":{"role":"assistant","stopReason":"error","errorMessage":"API 500","content":[]}})
    )
    .unwrap();
    drop(f);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    assert!(log.last_stop_error);
    let cp = log.checkpoint(&path, 1_000).unwrap();
    let restored = Log::restore(cp).unwrap();
    assert!(restored.last_stop_error);
    std::fs::remove_file(path).unwrap();
}
