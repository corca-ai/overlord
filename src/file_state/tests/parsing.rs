use super::{claude_user_event, feed_json};
use crate::file_state::State;
use crate::file_state::TAIL;
use crate::file_state::log::Log;
use crate::file_state::parse::{assistant_response, request_prefix, timestamp, user_request};
use crate::file_state::sessions::claude_task;
use serde_json::{Value, json};
use std::fs::File;
use std::io::Write;

fn response_clearing_cases() -> Vec<(Value, Option<&'static str>)> {
    let mut v = vec![
        (
            json!({"type":"event_msg","payload":{"type":"agent_message","message":"old answer"}}),
            Some("old answer"),
        ),
        (
            json!({"type":"event_msg","payload":{"type":"user_message","message":"new question"}}),
            None,
        ),
        (
            json!({"type":"response_item","payload":{"type":"reasoning","summary":[{"text":"private"}]}}),
            None,
        ),
        (
            json!({"type":"event_msg","payload":{"type":"agent_message","message":"new answer"}}),
            Some("new answer"),
        ),
    ];
    v.extend([
        (json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"tool output"}]}}), Some("new answer")),
        (json!({"type":"user","message":{"role":"user","content":"Claude question"}}), None),
        (json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Claude answer"}]}}), Some("Claude answer")),
        (json!({"type":"message","message":{"role":"user","content":[{"type":"text","text":"Pi question"}]}}), None),
    ]);
    v
}

#[test]
fn a_new_user_request_clears_the_previous_response_until_the_next_visible_answer() {
    let mut log = Log::default();
    for (record, expected) in response_clearing_cases() {
        feed_json(&mut log, record);
        assert_eq!(log.latest_response.as_deref(), expected);
    }
}

#[test]
fn visible_assistant_previews_exclude_reasoning_and_tools() {
    let mut log = Log::default();
    for record in [
        json!({"type":"event_msg","payload":{"type":"agent_message","message":"Codex visible"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","channel":"final","content":[{"type":"output_text","text":"Codex final"}]}}),
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"Claude visible"},{"type":"tool_use","name":"shell"}]}}),
        json!({"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"Pi visible\n두 번째 줄"}]}}),
    ] {
        let expected = assistant_response(&record).unwrap();
        feed_json(&mut log, record);
        assert_eq!(log.latest_response.as_ref(), Some(&expected));
    }
    for record in [
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","channel":"analysis","content":[{"type":"output_text","text":"private"}]}}),
        json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"},{"type":"tool_use","name":"shell"}]}}),
        json!({"type":"assistant","isSidechain":true,"message":{"role":"assistant","content":"subagent"}}),
    ] {
        feed_json(&mut log, record);
    }
    assert_eq!(log.latest_response.as_deref(), Some("Pi visible 두 번째 줄"));
}

#[test]
fn visible_assistant_previews_survive_restart() {
    let path = std::env::temp_dir().join(format!("overlord-response-{}", std::process::id()));
    let mut f = File::create(&path).unwrap();
    writeln!(f, "{}", json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"earlier visible response"}]}})).unwrap();
    f.write_all(&vec![b'x'; TAIL as usize + 128]).unwrap();
    f.write_all(b"\n").unwrap();
    drop(f);
    let mut restarted = Log::default();
    restarted.refresh(&path).unwrap();
    assert_eq!(restarted.latest_response.as_deref(), Some("earlier visible response"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn timestamp_utc() {
    assert_eq!(timestamp("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(timestamp("1970-01-01T00:00:01.12Z"), Some(1120));
    assert_eq!(timestamp("2026-12-02T01:00:00+09:00"), None);
    assert_eq!(timestamp("garbage"), None);
}

#[test]
fn request_records_exclude_context_tools_and_assistant_messages() {
    let mut log = Log::default();
    for v in [
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"첫 번째 요청\n두 번째 줄"}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"not a request"}]}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>injected</environment_context>"}]}}),
        json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"not a request"}]}}),
        json!({"type":"user","isMeta":true,"message":{"role":"user","content":"internal"}}),
        json!({"type":"user","isSidechain":true,"message":{"role":"user","content":"subagent"}}),
    ] {
        feed_json(&mut log, v);
    }
    assert_eq!(log.latest_request.as_deref(), Some("첫 번째 요청 두 번째 줄"));
    feed_json(
        &mut log,
        json!({"type":"event_msg","payload":{"type":"user_message","message":"newest"}}),
    );
    assert_eq!(log.latest_request.as_deref(), Some("newest"));
    assert!(log.state.is_none());
    feed_json(
        &mut log,
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_image","image_url":"file:///image.png"}]}}),
    );
    assert_eq!(log.latest_request.as_deref(), Some("[image]"));
}

#[test]
fn claude_and_pi_user_text_and_unicode_prefixes() {
    assert_eq!(
        user_request(&json!({"type":"user","message":{"role":"user","content":"Claude request"}})).as_deref(),
        Some("Claude request")
    );
    assert_eq!(
        user_request(
            &json!({"type":"message","message":{"role":"user","content":[{"type":"text","text":"Pi request"}]}})
        )
        .as_deref(),
        Some("Pi request")
    );
    assert_eq!(
        request_prefix("<environment_context>x</environment_context> actual").as_deref(),
        Some("actual")
    );
    assert_eq!(
        request_prefix("# AGENTS.md instructions for /tmp\n<INSTRUCTIONS>rules</INSTRUCTIONS>"),
        None
    );
    assert_eq!(request_prefix(&"한".repeat(241)), Some("한".repeat(240) + "…"));
}

#[test]
fn claude_internal_notifications_and_compact_summaries_do_not_replace_user_request() {
    let mut log = Log::default();
    for v in [
        json!({"type":"user","message":{"role":"user","content":"실제 사용자 요청"}}),
        json!({"type":"user","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"message":{"role":"user","content":"generated summary"}}),
        json!({"type":"user","promptSource":"system","origin":{"kind":"task-notification"},"queueTranscriptOnly":true,"message":{"role":"user","content":"<task-notification><task-id>x</task-id></task-notification>"}}),
        json!({"type":"user","message":{"role":"user","content":"<task-notification><task-id>legacy</task-id></task-notification> Read the output file"}}),
        json!({"type":"user","sourceToolAssistantUUID":"tool","toolUseResult":{},"message":{"role":"user","content":"tool output"}}),
    ] {
        feed_json(&mut log, v);
    }
    assert_eq!(log.latest_request.as_deref(), Some("실제 사용자 요청"));
}

fn finished_claude_turn() -> Log {
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "real request"));
    feed_json(
        &mut log,
        json!({"type":"assistant","timestamp":"2026-12-02T01:00:20Z","message":{"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"answer"}]}}),
    );
    log
}

#[test]
fn claude_local_outputs_and_interrupt_markers_are_ignored() {
    let mut log = finished_claude_turn();
    for text in [
        "<local-command-stdout>Set model to X</local-command-stdout>",
        "<local-command-caveat>Caveat: …</local-command-caveat>",
        "<bash-stdout>ok</bash-stdout><bash-stderr></bash-stderr>",
        "[Request interrupted by user]",
    ] {
        feed_json(&mut log, claude_user_event("30", text));
        assert_eq!(
            (log.latest_request.as_deref(), log.latest_response.as_deref()),
            (Some("real request"), Some("answer")),
            "{text}"
        );
    }
    feed_json(
        &mut log,
        json!({"type":"user","timestamp":"2026-12-02T01:00:31Z","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user for tool use]"}]}}),
    );
    assert_eq!(log.latest_request.as_deref(), Some("real request"));
}

const CLAUDE_CMD_CASES: [(&str, &str, &str); 4] = [
    (
        "40",
        "<command-name>/model</command-name>\n<command-message>model</command-message>\n<command-args></command-args>",
        "/model",
    ),
    (
        "41",
        "<command-message>code-review</command-message>\n<command-name>/code-review</command-name>\n<command-args>high  --fix</command-args>",
        "/code-review high --fix",
    ),
    ("42", "<bash-input>git status</bash-input>", "!git status"),
    ("43", "<command-name></command-name>", "!git status"),
];

#[test]
fn claude_commands_and_shell_escapes_neither_show_markup_nor_restart_the_clock() {
    let mut log = finished_claude_turn();
    let finished = log.task.clone().unwrap();
    for (sec, input, expected) in CLAUDE_CMD_CASES {
        feed_json(&mut log, claude_user_event(sec, input));
        assert_eq!(log.latest_request.as_deref(), Some(expected));
        assert_eq!(log.latest_response, None);
    }
    let task = log.task.clone().unwrap();
    assert_eq!(
        (task.started_at, task.finished_at),
        (finished.started_at, finished.finished_at)
    );
    assert_eq!(
        request_prefix("  plain <command-name> text"),
        Some("plain <command-name> text".into())
    );
}

#[test]
fn claude_interrupts_close_the_turn_and_do_not_bleed_into_later_commands() {
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("50", "second request"));
    feed_json(
        &mut log,
        json!({"type":"assistant","timestamp":"2026-12-02T01:00:52Z","message":{"role":"assistant","stop_reason":"tool_use"}}),
    );
    feed_json(&mut log, claude_user_event("55", "[Request interrupted by user]"));
    let interrupted = log.task.clone().unwrap();
    assert_eq!(
        interrupted.finished_at.map(|end| end - interrupted.started_at),
        Some(5_000)
    );
    assert_eq!(log.latest_request.as_deref(), Some("second request"));
    feed_json(
        &mut log,
        json!({"type":"user","timestamp":"2026-12-02T01:31:00Z","message":{"role":"user","content":"<command-name>/code-review</command-name><command-args></command-args>"}}),
    );
    let working = State {
        kind: "working",
        since: timestamp("2026-12-02T01:31:01Z").unwrap(),
        approx: false,
        source: "claude_session",
        session_id: None,
    };
    let turn = claude_task(Some(&log), Some(&working)).unwrap();
    assert_eq!((turn.started_at, turn.finished_at), (working.since, None));
}

fn codex_user_record(text: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}})
}

#[test]
fn a_loaded_codex_skill_does_not_replace_the_request_it_serves() {
    let mut log = Log::default();
    feed_json(&mut log, codex_user_record("review the open pull request"));
    feed_json(
        &mut log,
        json!({"type":"event_msg","payload":{"type":"agent_message","message":"on it"}}),
    );
    let injected = [
        "<skill>\n<name>code-review</name>\n<path>/skills/code-review/SKILL.md</path>\n</skill>",
        "<skill>\n<name>security-review</name>\n<path>/skills/security-review/SKILL.md</path>\n</skill>",
        "<subagent_notification>{\"agent_id\":\"a\",\"status\":{\"completed\":\"done\"}}</subagent_notification>",
        "<codex_internal_context source=\"goal\">resume state</codex_internal_context>",
    ];
    for text in injected {
        feed_json(&mut log, codex_user_record(text));
        assert_eq!(
            (log.latest_request.as_deref(), log.latest_response.as_deref()),
            (Some("review the open pull request"), Some("on it"))
        );
    }
    assert_eq!(
        request_prefix("<skill><name>x</name></skill> and then the user's own words").as_deref(),
        Some("and then the user's own words")
    );
    assert_eq!(request_prefix("<skill>never closed"), None);
    let shell = "<user_shell_command>\n<command>\ngit status --short\n</command>\n<result>\nExit code: 0\n</result>\n</user_shell_command>";
    feed_json(&mut log, codex_user_record(shell));
    assert_eq!(log.latest_request.as_deref(), Some("!git status --short"));
}

const TEAMMATE_MAIL: [(&str, &str); 3] = [
    (
        "20",
        "Another Claude session sent a message:\n<teammate-message teammate_id=\"reviewer\" color=\"blue\">\nreport\n</teammate-message>",
    ),
    (
        "30",
        "<teammate-message teammate_id=\"reviewer\">{\"type\":\"idle_notification\"}</teammate-message>",
    ),
    (
        "40",
        "<cross-session-message from=\"worker\">done</cross-session-message>",
    ),
];

#[test]
fn messages_from_other_agent_sessions_are_not_the_users_request() {
    let mut log = Log::default();
    feed_json(&mut log, claude_user_event("00", "the request the user typed"));
    feed_json(
        &mut log,
        json!({"type":"assistant","timestamp":"2026-12-02T01:00:05Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"text","text":"working on it"}]}}),
    );
    let started = log.task.clone().unwrap().started_at;
    for (sec, text) in TEAMMATE_MAIL {
        feed_json(&mut log, claude_user_event(sec, text));
        assert_eq!(
            (log.latest_request.as_deref(), log.latest_response.as_deref()),
            (Some("the request the user typed"), Some("working on it"))
        );
        assert_eq!(
            log.task.as_ref().map(|t| (t.started_at, t.finished_at)),
            Some((started, None))
        );
    }
    assert_eq!(
        request_prefix("Tell me about <teammate-message> tags").as_deref(),
        Some("Tell me about <teammate-message> tags")
    );
}

#[test]
fn a_forked_rollout_keeps_its_own_identity_not_its_parents() {
    let mut log = Log::default();
    for v in [
        json!({"type":"session_meta","payload":{"id":"child","cwd":"/work","source":{"subagent":{"thread_spawn":{}}},"thread_source":"subagent","forked_from_id":"parent"}}),
        json!({"type":"session_meta","payload":{"id":"parent","cwd":"/elsewhere","source":"vscode","thread_source":"user"}}),
        json!({"type":"event_msg","timestamp":"2026-12-02T01:00:00Z","payload":{"type":"task_started","turn_id":"t"}}),
    ] {
        feed_json(&mut log, v);
    }
    assert_eq!(
        (log.session_id.as_deref(), log.cwd.as_str(), log.user),
        (Some("child"), "/work", false)
    );
    assert_eq!(log.state.as_ref().unwrap().session_id.as_deref(), Some("child"));
    let mut pi = Log::default();
    for id in ["own", "copied"] {
        feed_json(&mut pi, json!({"type":"session","id":id,"cwd":"/pi"}));
    }
    assert_eq!(pi.session_id.as_deref(), Some("own"));
}

#[test]
fn times_are_read_as_the_system_reads_them() {
    for days in (0..60_000).step_by(7) {
        let secs = days * 86_400 + days * 7919 % 86_400;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        // SAFETY: both pointers are to live values of the right type.
        unsafe { libc::gmtime_r(&secs, &mut tm) };
        let date = format!("{}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday);
        let text = format!("{date}T{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
        assert_eq!(crate::fs_util::parse_utc_iso_secs(&text), Some(secs), "{text}");
    }
    for wrong in [
        "2026-13-01T00:00:00",
        "2026-01-01 00:00:00",
        "2026-01-01T24:00:00",
        "é026-1-01T00:00:0",
    ] {
        assert_eq!(crate::fs_util::parse_utc_iso_secs(wrong), None, "{wrong}");
    }
}
