use super::{claude_user_event, event, feed_json};
use crate::file_state::codex::{apply_action_required, apply_served, codex_initial_state, codex_log};
use crate::file_state::log::Log;
use crate::file_state::parse::timestamp;
use crate::file_state::sessions::{claude_between_turns, claude_task};
use crate::file_state::{LIVE_RECORD, MAX_RECORD, State, Task};
use crate::procs::{self, Agent};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::PathBuf;

#[test]
fn fresh_codex_ready_title_is_idle_without_inventing_task_history() {
    let mut seen = HashMap::new();
    let title = "Ready | 01a236d3-c3a9-7ea0-a8c8-5f26e...";
    let state = codex_initial_state(&mut seen, 123, 100, title, 1000).unwrap();
    assert_eq!((state.kind, state.since), ("idle", 1000));
    assert_eq!(
        codex_initial_state(&mut seen, 123, 100, title, 2000).unwrap().since,
        1000
    );
    let working = codex_initial_state(&mut seen, 123, 100, "Working | 01a236d3-c3a9-7ea0-a8c8-5f26e...", 3000).unwrap();
    assert_eq!((working.kind, working.since), ("working", 3000));
    assert_eq!(
        codex_initial_state(&mut seen, 123, 100, title, 4000).unwrap().since,
        4000
    );
    assert_eq!(
        codex_initial_state(&mut seen, 123, 200, title, 5000).unwrap().since,
        5000
    );
    assert!(codex_initial_state(&mut seen, 123, 200, "Ready | no ID", 6000).is_none());
}

fn two_codex_logs(first: &str, second: &str) -> HashMap<PathBuf, Log> {
    let mut logs = HashMap::new();
    for (id, request) in [(first, "first request"), (second, "second request")] {
        let mut log = Log::default();
        feed_json(
            &mut log,
            json!({"type":"session_meta","payload":{"id":id,"cwd":"/same","source":"cli"}}),
        );
        feed_json(
            &mut log,
            json!({"type":"event_msg","payload":{"type":"user_message","message":request}}),
        );
        logs.insert(PathBuf::from(id), log);
    }
    logs
}

#[test]
fn codex_titles_disambiguate_shared_cwd_and_follow_thread_switches() {
    let first = "01a219bf-84ea-7870-9e2b-d5dfe7f6dbeb";
    let second = "01a236f5-c776-7772-9897-c32c0dbc03a9";
    let logs = two_codex_logs(first, second);
    assert!(codex_log(&logs, "/same", None, "old title", false).is_none());
    let title = format!("Working | project | {}...", &first[..29]);
    let matched = codex_log(&logs, "/same", None, &title, false).unwrap().1;
    assert_eq!(matched.latest_request.as_deref(), Some("first request"));
    let exact = HashSet::from([PathBuf::from(first)]);
    let switched = codex_log(&logs, "/different", Some(&exact), second, false).unwrap().1;
    assert_eq!(switched.latest_request.as_deref(), Some("second request"));
    assert!(
        codex_log(
            &logs,
            "/same",
            Some(&exact),
            "01a29999-0000-7000-8000-000000000000",
            true
        )
        .is_none()
    );
    assert!(codex_log(&logs, "/same", None, "01a2...", true).is_none());
}

#[test]
fn codex_abbreviated_id_requires_unique_match() {
    let first = "01a219bf-84ea-7870-9e2b-d5dfe7f6dbeb";
    let second = "01a236f5-c776-7772-9897-c32c0dbc03a9";
    let mut logs = two_codex_logs(first, second);
    let collision = "01a219bf-84ea-7870-9e2b-d5dfe7f6ffff";
    logs.insert(
        PathBuf::from(collision),
        Log {
            agent: Some(Agent::Codex),
            user: true,
            session_id: Some(collision.into()),
            cwd: "/same".into(),
            ..Log::default()
        },
    );
    let title = format!("Working | project | {}...", &first[..29]);
    assert!(codex_log(&logs, "/same", None, &title, false).is_none());
    assert_eq!(
        codex_log(&logs, "/same", None, first, false)
            .unwrap()
            .1
            .session_id
            .as_deref(),
        Some(first)
    );
}

#[test]
fn partial_and_same_state_keep_transition_time() {
    let mut log = Log::default();
    let first = event("task_started", "2026-12-02T01:00:00.123Z");
    log.feed(&first[..20]);
    assert!(log.state.is_none());
    log.feed(&first[20..]);
    let at = log.state.as_ref().unwrap().since;
    log.feed(&event("task_started", "2026-12-02T01:01:00Z"));
    assert_eq!(log.state.as_ref().unwrap().since, at);
    log.feed(&event("task_complete", "2026-12-02T01:02:00Z"));
    assert_eq!(log.state.as_ref().unwrap().kind, "idle");
    log.feed(&event("task_started", "2026-12-02T01:03:00Z"));
    log.feed(&event("turn_aborted", "2026-12-02T01:04:00Z"));
    assert_eq!(log.state.as_ref().unwrap().kind, "idle");
}

#[test]
fn codex_task_timing_survives_completion_and_distinguishes_turns() {
    let mut log = Log::default();
    let row = |kind: &str, at: &str, id: &str| json!({"type":"event_msg","timestamp":at,"payload":{"type":kind,"turn_id":id}});
    feed_json(&mut log, row("task_started", "2026-12-02T01:00:00Z", "one"));
    let start = log.task.as_ref().unwrap().started_at;
    feed_json(&mut log, row("task_started", "2026-12-02T01:00:10Z", "one"));
    assert_eq!(log.task.as_ref().unwrap().started_at, start);
    feed_json(&mut log, row("task_complete", "2026-12-02T01:00:30Z", "one"));
    assert_eq!(log.task.as_ref().unwrap().finished_at, Some(start + 30_000));
    feed_json(&mut log, row("task_complete", "2026-12-02T01:01:00Z", "one"));
    assert_eq!(log.task.as_ref().unwrap().finished_at, Some(start + 30_000));
    feed_json(&mut log, row("task_started", "2026-12-02T01:02:00Z", "two"));
    assert_eq!(log.task.as_ref().unwrap().started_at, start + 120_000);
    feed_json(&mut log, row("task_started", "2026-12-02T01:03:00Z", "three"));
    assert_eq!(log.task.as_ref().unwrap().started_at, start + 180_000);
    feed_json(&mut log, row("task_complete", "2026-12-02T01:03:10Z", "two"));
    assert!(log.task.as_ref().unwrap().finished_at.is_none());
    assert_eq!(log.state.as_ref().unwrap().kind, "working");
    feed_json(&mut log, row("turn_aborted", "2026-12-02T01:03:20Z", "three"));
    assert_eq!(log.task.as_ref().unwrap().finished_at, Some(start + 200_000));
}

#[test]
fn claude_task_clock_follows_requests_and_final_answers() {
    let mut log = Log::default();
    for v in [
        json!({"type":"user","timestamp":"2026-12-02T01:00:00Z","message":{"role":"user","content":"request"}}),
        json!({"type":"assistant","timestamp":"2026-12-02T01:00:05Z","message":{"role":"assistant","stop_reason":"tool_use"}}),
        json!({"type":"user","timestamp":"2026-12-02T01:00:06Z","message":{"role":"user","content":[{"type":"tool_result","content":"result"}]}}),
        json!({"type":"user","isMeta":true,"timestamp":"2026-12-02T01:00:07Z","message":{"role":"user","content":"injected"}}),
        json!({"type":"assistant","isSidechain":true,"timestamp":"2026-12-02T01:00:08Z","message":{"role":"assistant","stop_reason":"end_turn"}}),
    ] {
        feed_json(&mut log, v);
    }
    let start = log.task.as_ref().unwrap().started_at;
    assert!(log.task.as_ref().unwrap().finished_at.is_none());
    feed_json(
        &mut log,
        json!({"type":"assistant","timestamp":"2026-12-02T01:00:30Z","message":{"stop_reason":"end_turn"}}),
    );
    assert_eq!(log.task.as_ref().unwrap().finished_at, Some(start + 30_000));
    feed_json(
        &mut log,
        json!({"type":"system","subtype":"turn_duration","isMeta":true,"timestamp":"2026-12-02T01:00:31Z","durationMs":30_500}),
    );
    let task = log.task.as_ref().unwrap();
    assert_eq!(task.finished_at.unwrap() - task.started_at, 30_500);
}

#[test]
fn pi_task_clock_follows_requests_and_final_answers() {
    let mut log = Log::default();
    for v in [
        json!({"type":"message","timestamp":"2026-12-02T01:02:00Z","message":{"role":"user","content":"Pi request"}}),
        json!({"type":"message","timestamp":"2026-12-02T01:02:10Z","message":{"role":"assistant","stopReason":"toolUse"}}),
    ] {
        feed_json(&mut log, v);
    }
    assert!(log.task.as_ref().unwrap().finished_at.is_none());
    feed_json(
        &mut log,
        json!({"type":"message","timestamp":"2026-12-02T01:02:45Z","message":{"role":"assistant","stopReason":"stop"}}),
    );
    let task = log.task.as_ref().unwrap();
    assert_eq!(task.finished_at.unwrap() - task.started_at, 45_000);
}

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
fn oversized_record_does_not_block_next_event() {
    let mut log = Log::default();
    log.feed(&vec![b'x'; LIVE_RECORD + 1]);
    log.feed(b"\n");
    log.feed(&event("task_complete", "2026-12-02T01:02:00Z"));
    assert_eq!(log.state.unwrap().kind, "idle");
}

#[test]
fn a_prompt_with_a_pasted_image_still_registers_as_a_request() {
    let image = "A".repeat(2 * MAX_RECORD + 12_345);
    let record = serde_json::to_vec(&json!({"type":"user","timestamp":"2026-12-02T01:00:00Z","message":{"role":"user","content":[
        {"type":"image","source":{"type":"base64","media_type":"image/png","data":image}},{"type":"text","text":"what is in this screenshot?"}]}})).unwrap();
    assert!(record.len() > 2 * MAX_RECORD && record.len() < LIVE_RECORD);
    let mut log = Log {
        latest_request: Some("earlier".into()),
        latest_response: Some("earlier answer".into()),
        ..Log::default()
    };
    for piece in record.chunks(300_000) {
        log.feed(piece);
    }
    assert_eq!(log.latest_request.as_deref(), Some("earlier"));
    log.feed(b"\n");
    assert_eq!(
        (log.latest_request.as_deref(), log.latest_response.as_deref()),
        (Some("what is in this screenshot?"), None)
    );
    assert_eq!(log.task.as_ref().map(|t| t.finished_at), Some(None));
    assert_eq!(log.framer.partial_len(), 0);
}

#[test]
fn open_file_paths_are_native_and_accurate() {
    let path = std::env::temp_dir().join(format!("overlord-open-file-test-{}", std::process::id()));
    let file = File::create(&path).unwrap();
    assert!(procs::open_files_matching(std::process::id() as i32, |_| true).contains(&path.canonicalize().unwrap()));
    drop(file);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn codex_stuck_ready_title_does_not_flip_working_rollout_to_idle() {
    use super::super::codex::{CodexTitleTrack, reconcile_codex_title_state};
    let (pid, id, now) = (
        std::process::id() as i32,
        "01a1f40f-718f-7300-aeea-b8fca3a11ec7",
        crate::now_ms(),
    );
    let (ready, working, path) = (
        format!("Ready | proj | {id}"),
        format!("Working | proj | {id}"),
        PathBuf::from("rollout.jsonl"),
    );
    let mut log = Log {
        modified: i128::from(now.saturating_sub(30_000)) * 1_000_000,
        ..Log::default()
    };
    let mut st = Some(State {
        kind: "working",
        since: now.saturating_sub(60_000),
        approx: true,
        source: "codex_rollout",
        session_id: Some(id.into()),
    });
    let mut titles: HashMap<i32, CodexTitleTrack> = HashMap::new();
    reconcile_codex_title_state(&mut titles, pid, &ready, Some((&path, &log)), &mut st);
    assert_eq!(st.as_ref().unwrap().kind, "working");
    reconcile_codex_title_state(&mut titles, pid, &working, Some((&path, &log)), &mut st);
    // Final rollout write advancing mtime on the Working -> Ready scan must not clobber 15s recovery.
    log.modified = i128::from(now.saturating_sub(20_000)) * 1_000_000;
    reconcile_codex_title_state(&mut titles, pid, &ready, Some((&path, &log)), &mut st);
    assert_eq!(st.as_ref().unwrap().kind, "idle");
    assert_eq!(st.as_ref().unwrap().source, "codex_title");
}

/// The state of a Codex pane whose rollout says the turn is running, under `title`.
fn running_turn_under_title(title: &str) -> State {
    let mut st = Some(State {
        kind: "working",
        since: 1000,
        approx: false,
        source: "codex_rollout",
        session_id: Some("01a1f40f-718f-7300-aeea-b8fca3a11ec7".into()),
    });
    let pid = std::process::id() as i32;
    if !apply_action_required(&mut HashMap::new(), pid, title, &mut st) {
        super::super::codex::reconcile_codex_title_state(&mut HashMap::new(), pid, title, None, &mut st);
    }
    st.unwrap()
}

#[test]
fn codex_approval_prompt_title_marks_a_running_turn_as_needing_the_user() {
    for title in [
        "[ . ] Action Required | Run touch probe | proj",
        "[ ! ] Action Required | Run touch probe | proj",
        "[ ! ] Action Required",
    ] {
        let st = running_turn_under_title(title);
        assert_eq!((st.kind, st.approx), ("needs_you", false), "{title}");
        assert!(st.since > 1000, "it dates from the prompt, not from the turn");
    }
    // The spinner of a running turn, an idle title, and a thread merely named like the status.
    for title in [
        "⠹ Run touch probe | proj",
        "Run touch probe | proj",
        "Action Required | proj",
        "proj | [ ! ] Action Required",
    ] {
        assert_eq!(running_turn_under_title(title).kind, "working", "{title}");
    }
}

#[test]
fn a_codex_approval_prompt_counts_whichever_rollout_is_the_panes() {
    // Two sessions of one folder: which rollout is this one's is not known, the prompt is.
    let (mut asked, mut unknown) = (HashMap::new(), None);
    assert!(apply_action_required(
        &mut asked,
        1,
        "[ ! ] Action Required | proj",
        &mut unknown
    ));
    let since = unknown.unwrap().since;
    let mut later = None;
    apply_action_required(&mut asked, 1, "[ . ] Action Required | proj", &mut later);
    assert_eq!(
        later.map(|st| (st.kind, st.since)),
        Some(("needs_you", since)),
        "one prompt, blinking"
    );
    assert!(!apply_action_required(&mut asked, 1, "⠹ proj", &mut None));
    assert!(asked.is_empty());
}

#[test]
fn a_codex_rollout_is_the_current_thread_only_while_open_and_named_by_the_title() {
    use super::super::codex::is_current_thread;
    let (first, second) = (
        "01a236f4-cb45-7670-9ad8-8ee12c0ffee0",
        "01a236f5-0000-7670-9ad8-8ee12c0ffee0",
    );
    let (old, other) = (PathBuf::from(first), PathBuf::from(second));
    let open = HashSet::from([old.clone()]);
    let named = "Ready | proj | 01a236f4-cb45-7670-9ad8-8ee12...";
    assert!(is_current_thread(&old, Some(&open), named));
    // The default title names no thread: nothing shows whether /clear has happened.
    for title in ["Fix the bug | proj", "proj", "[ ! ] Action Required | proj"] {
        assert!(!is_current_thread(&old, Some(&open), title), "{title}");
    }
    // Named by the title, but held open by another process or by none that is known.
    assert!(!is_current_thread(&other, Some(&open), named));
    assert!(!is_current_thread(&old, None, named));
    // After /clear the title names the new thread: the rollout still open is not even found.
    let cleared = "Ready | proj | 01a236f6-1111-7670-9ad8-8ee12...";
    assert!(codex_log(&two_codex_logs(first, second), "/same", Some(&open), cleared, true).is_none());
}

#[test]
fn pi_error_stop_reason_marks_error_state() {
    let mut log = Log::default();
    feed_json(
        &mut log,
        json!({"type":"message","timestamp":"2026-12-02T01:00:00Z","message":{"role":"user","content":[{"type":"text","text":"hi"}]}}),
    );
    feed_json(
        &mut log,
        json!({"type":"message","timestamp":"2026-12-02T01:00:05Z","message":{"role":"assistant","content":[],"stopReason":"error"}}),
    );
    assert!(log.last_stop_error);
    feed_json(
        &mut log,
        json!({"type":"message","timestamp":"2026-12-02T01:00:10Z","message":{"role":"user","content":[{"type":"text","text":"retry"}]}}),
    );
    assert!(!log.last_stop_error);
}

#[test]
fn the_word_of_codex_s_server_is_final_but_the_rollout_tells_since_when() {
    let state = |kind| State {
        kind,
        since: 100,
        approx: true,
        source: "codex_rollout",
        session_id: Some("t".into()),
    };
    let mut served = HashMap::new();
    let mut asked = |kind, rollout: Option<State>, now| {
        let mut shown = rollout;
        apply_served(&mut served, 7, kind, &mut shown, now);
        let shown = shown.unwrap();
        (shown.kind, shown.since, shown.source)
    };
    let working = || Some(state("working"));
    assert_eq!(asked("working", working(), 500), ("working", 100, "codex_rollout"));
    assert_eq!(asked("needs_you", working(), 600), ("needs_you", 600, "codex_server"));
    assert_eq!(asked("needs_you", working(), 700), ("needs_you", 600, "codex_server"));
    assert_eq!(asked("working", working(), 800), ("working", 100, "codex_rollout"));
    assert_eq!(asked("needs_you", None, 900), ("needs_you", 900, "codex_server"));
}
