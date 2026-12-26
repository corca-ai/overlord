use super::{claude_user_event, feed_json};
use crate::file_state::log::Log;
use crate::file_state::parse::timestamp;
use crate::file_state::sessions::{claude_between_turns, claude_task, open_questions};
use crate::file_state::{State, Task};
use serde_json::{Value, json};

fn claude_state(kind: &'static str, since: u64) -> State {
    State {
        kind,
        since,
        approx: false,
        source: "claude_session",
        session_id: None,
    }
}

fn open_log_at(start: u64) -> Log {
    Log {
        task: Some(Task {
            started_at: start,
            finished_at: None,
        }),
        ..Log::default()
    }
}

fn claude_answer(second: &str, block: &str) -> Value {
    json!({
        "type": "assistant",
        "timestamp": format!("2026-12-02T01:00:{second}Z"),
        "message": { "stop_reason": "end_turn", "content": [{ "type": block }] }
    })
}

/// The kind a busy session status is reported as, given its transcript.
fn busy_with(log: &Log, start: u64) -> (&'static str, u64, &'static str) {
    let mut state = Some(claude_state("working", start));
    claude_between_turns(&mut state, Some(log), || false);
    state.map_or(("", 0, ""), |s| (s.kind, s.since, s.source))
}

#[test]
fn a_claude_turn_ends_with_the_final_answer_of_its_main_chain() {
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "request"));
    // The thinking block of the final answer is not yet the answer.
    feed_json(&mut log, claude_answer("04", "thinking"));
    assert_eq!(log.turn_ended, None);
    feed_json(&mut log, claude_answer("05", "text"));
    // Neither a subagent's records nor a command typed at the prompt continue the turn.
    let mut sidechain = claude_answer("06", "tool_use");
    sidechain["isSidechain"] = json!(true);
    feed_json(&mut log, sidechain);
    feed_json(
        &mut log,
        claude_user_event("07", "<local-command-stdout>ok</local-command-stdout>"),
    );
    assert_eq!(log.turn_ended, Some(start + 5_000));
    // A message nobody typed starts a turn as well: a teammate's, a finished task's.
    feed_json(
        &mut log,
        claude_user_event("20", "<teammate-message>done</teammate-message>"),
    );
    assert_eq!(log.turn_ended, None);
    feed_json(&mut log, claude_user_event("30", "[Request interrupted by user]"));
    assert_eq!(log.turn_ended, Some(start + 30_000));
}

#[test]
fn a_claude_turn_that_ended_is_idle_though_its_status_stays_busy() {
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "request"));
    assert_eq!(busy_with(&log, start), ("working", start, "claude_session"));
    // The status went busy with the request and stays so while a teammate is there.
    feed_json(&mut log, claude_answer("05", "text"));
    assert_eq!(busy_with(&log, start), ("idle", start + 5_000, "claude_turn_ended"));
    // A status written after the answer belongs to a turn the transcript does not show yet.
    assert_eq!(busy_with(&log, start + 6_000).0, "working");
    let idle = claude_state("idle", start + 5_000);
    assert_eq!(
        claude_task(Some(&log), Some(&idle)).and_then(|task| task.finished_at),
        Some(start + 5_000)
    );
    for (kind, source) in [("needs_you", "claude_session"), ("working", "claude_transcript")] {
        let mut other = Some(State {
            source,
            ..claude_state(kind, start)
        });
        claude_between_turns(&mut other, Some(&log), || false);
        assert_eq!(other.map(|s| s.kind), Some(kind));
    }
}

#[test]
fn a_claude_session_works_while_agents_it_started_do() {
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "request"));
    feed_json(&mut log, claude_answer("05", "text"));
    let mut state = Some(claude_state("working", start));
    assert!(claude_between_turns(&mut state, Some(&log), || true));
    let state = state.unwrap();
    assert_eq!((state.kind, state.since), ("working", start));
    // The time goes on from the request, though the turn it began has ended.
    log.task.as_mut().unwrap().finish(start + 5_000);
    let task = claude_task(Some(&log), Some(&state)).unwrap();
    assert_eq!((task.started_at, task.finished_at), (start, None));
}

#[test]
fn a_conversation_compacted_while_the_agent_rests_does_not_set_it_to_work() {
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "request"));
    feed_json(&mut log, claude_answer("05", "text"));
    let before = format!("{:?}", busy_with(&log, start));
    let mut summary = claude_user_event("40", "This session is being continued");
    summary["isCompactSummary"] = json!(true);
    feed_json(&mut log, summary);
    assert_eq!(format!("{:?}", busy_with(&log, start)), before);
}

#[test]
fn claude_native_status_closes_a_task_without_counting_idle_time() {
    let start = timestamp("2026-12-02T01:00:00Z").unwrap();
    let mut log = open_log_at(start);
    let idle = claude_state("idle", start + 30_000);
    let task = claude_task(Some(&log), Some(&idle)).unwrap();
    assert_eq!(task.finished_at, Some(start + 30_000));
    log.task = Some(task);
    let later = claude_task(Some(&log), Some(&claude_state("idle", start + 60_000))).unwrap();
    assert_eq!(later.finished_at, Some(start + 30_000));
    let next = claude_task(Some(&log), Some(&claude_state("working", start + 120_000))).unwrap();
    assert_eq!((next.started_at, next.finished_at), (start + 120_000, None));
    assert!(claude_task(None, Some(&idle)).is_none());
    let unfinished = open_log_at(start);
    assert!(claude_task(Some(&unfinished), Some(&claude_state("idle", start - 1))).is_none());
    let still_working = claude_task(Some(&unfinished), Some(&claude_state("working", start - 1))).unwrap();
    assert!(still_working.finished_at.is_none());
    // An intermediate end_turn while native status remains working must not freeze the timer.
    let reopened = claude_task(Some(&log), Some(&claude_state("working", start + 10))).unwrap();
    assert_eq!((reopened.started_at, reopened.finished_at), (start, None));
}

#[test]
fn nobody_waits_for_the_answer_to_a_question_whose_process_is_gone() {
    let ask = |name: &str| {
        let arguments = json!({"questions": [{"title": "Which one?"}]}).to_string();
        json!({"type": "response_item", "payload": {"type": "function_call", "name": name, "call_id": name, "arguments": arguments}})
    };
    let mut log = Log::default();
    feed_json(&mut log, ask("request_user_input"));
    feed_json(&mut log, ask("request_user_input_async"));
    let me = std::process::id() as i32;
    log.modified = i128::from(crate::now_ms()) * 1_000_000;
    assert_eq!(open_questions(Some(&log), None, me), 2);
    // Claude Code says itself that it waits for nothing.
    let mut state = claude_state("idle", 0);
    assert_eq!(open_questions(Some(&log), Some(&state), me), 1);
    state.source = "codex_rollout";
    assert_eq!(open_questions(Some(&log), Some(&state), me), 2);
    log.modified = 0;
    assert_eq!(open_questions(Some(&log), Some(&state), me), 1);
}
