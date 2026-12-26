use super::feed_json;
use crate::file_state::codex::title_run_state;
use crate::file_state::log::Log;
use serde_json::json;

#[test]
fn live_activity_tracks_codex_tools_and_exec_wrappers() {
    let mut codex = Log::default();
    feed_json(
        &mut codex,
        json!({"type":"event_msg","timestamp":"2026-12-04T01:00:00Z","payload":{"type":"task_started","turn_id":"t1"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Thinking…"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"wait_agent","arguments":"{\"timeout_ms\":60000}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Waiting for subagent…"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"text(await tools.apply_patch(\"*** Begin Patch\\n*** Update File: /repo/src/live.rs\\n\"))"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Edit live.rs"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"text(await tools.exec_command({cmd:\"cd /repo && cargo test --release\"}))"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Run: cargo test --release"));
}

#[test]
fn live_activity_preserves_codex_commentary_and_clears_on_turn_end() {
    let mut codex = Log::default();
    let msg = "테스트 통과 확인 후 배포 준비 중입니다.";
    for v in [
        json!({"type":"event_msg","timestamp":"2026-12-04T01:00:00Z","payload":{"type":"task_started","turn_id":"t1"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":msg}]}}),
    ] {
        feed_json(&mut codex, v);
    }
    assert_eq!(codex.activity.as_deref(), Some(msg));
    for v in [
        json!({"type":"response_item","payload":{"type":"reasoning","summary":[]}}),
        json!({"type":"response_item","payload":{"type":"function_call","name":"wait_agent","arguments":"{\"timeout_ms\":30000}"}}),
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"text(await tools.write_stdin({session_id:1,chars:\"\"}))"}}),
    ] {
        feed_json(&mut codex, v);
    }
    assert_eq!(codex.activity.as_deref(), Some(msg));
    feed_json(
        &mut codex,
        json!({"type":"event_msg","timestamp":"2026-12-04T01:00:10Z","payload":{"type":"task_complete","turn_id":"t1"}}),
    );
    assert_eq!(codex.activity, None);
}

#[test]
fn live_activity_formats_codex_namespaced_and_messaging_tools() {
    let mut codex = Log::default();
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"send_message","arguments":"{\"target\":\"/root/issue303_review\",\"message\":\"gAAAAABr...\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Message → issue303_review"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"functions.followup_task","arguments":"{\"target\":\"/root/worker_1\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Task → worker_1"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"mcp__fs__edit","arguments":"{\"file_path\":\"/repo/src/main.rs\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Edit main.rs"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"tools:Write","arguments":"{\"path\":\"/repo/README.md\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Write README.md"));
}

#[test]
fn live_activity_tracks_claude_tools_and_clears_on_turn_end() {
    let mut claude = Log::default();
    feed_json(
        &mut claude,
        json!({"type":"user","timestamp":"2026-12-04T01:00:00Z","message":{"role":"user","content":"fix it"}}),
    );
    assert_eq!(claude.activity.as_deref(), Some("Thinking…"));
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:02Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"Edit","input":{"file_path":"/repo/web/src/PaneTree.svelte"}}]}}),
    );
    assert_eq!(claude.activity.as_deref(), Some("Edit PaneTree.svelte"));
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:03Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"text","text":"리베이스 완료 후 타입 오류를 고치는 중입니다."},{"type":"tool_use","name":"Bash","input":{"command":"cargo test"}}]}}),
    );
    assert_eq!(
        claude.activity.as_deref(),
        Some("리베이스 완료 후 타입 오류를 고치는 중입니다.")
    );
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:05Z","message":{"role":"assistant","stop_reason":"max_tokens","content":[{"type":"text","text":"truncated"}]}}),
    );
    assert_eq!(claude.activity, None);
    assert!(claude.task.as_ref().unwrap().finished_at.is_some());
}

#[test]
fn title_run_state_parses_codex_status_titles() {
    assert_eq!(
        title_run_state("Working | fix bug | 01a236f4-cb45-7670-9ad8-8ee12..."),
        Some("working")
    );
    assert_eq!(
        title_run_state("Ready | 01a236f4-cb45-7670-9ad8-8ee12..."),
        Some("idle")
    );
    assert_eq!(
        title_run_state("Waiting | 01a236f4-cb45-7670-9ad8-8ee12..."),
        Some("needs_you")
    );
    assert_eq!(title_run_state("Working | no-uuid-here"), None);
}

#[test]
fn handles_new_codex_agent_and_wait_tools() {
    let mut codex = Log::default();
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"spawn_agent","arguments":"{\"task_name\":\"audit_parser\",\"message\":\"check logs\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Agent: audit_parser"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"wait","arguments":"{\"yield_time_ms\":5000}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Agent: audit_parser"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"function_call","name":"interrupt_agent","arguments":"{\"target\":\"/root/worker_2\"}"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Interrupt → worker_2"));
}

#[test]
fn handles_claude_pasted_content_bloat_skip_and_mcp_tools() {
    let mut claude = Log::default();
    feed_json(
        &mut claude,
        json!({"type":"user","timestamp":"2026-12-04T01:00:00Z","message":{"role":"user","content":"<pasted_content id=\"2b8f\">\nsome long paste\n</pasted_content id=\"2b8f\">\n\n이 화면 왜 흔들릴까?"}}),
    );
    assert_eq!(claude.latest_request.as_deref(), Some("이 화면 왜 흔들릴까?"));
    feed_json(
        &mut claude,
        json!({"type":"api-request-blob","timestamp":"2026-12-04T01:00:01Z","payload":"huge"}),
    );
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:02Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"mcp__claude-in-chrome__computer","input":{"action":"click","action_summary":"Click Deploy button"}}]}}),
    );
    assert_eq!(claude.activity.as_deref(), Some("computer: Click Deploy button"));
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:03Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"Yield","input":{}}]}}),
    );
    assert_eq!(claude.activity.as_deref(), Some("computer: Click Deploy button"));
    feed_json(
        &mut claude,
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:04Z","message":{"role":"assistant","stop_reason":"tool_use","content":[{"type":"tool_use","name":"SendMessage","input":{"recipient":"reviewer"}}]}}),
    );
    assert_eq!(claude.activity.as_deref(), Some("Message → reviewer"));
}

#[test]
fn parses_codex_eval_load_web_run_view_image_and_skips_js_helpers() {
    let mut codex = Log::default();
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"await eval(load(''))(`git grep -il 'lean' -- '*.md'`)"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Run: git grep -il 'lean' -- '*.md'"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"text(ALL_TOOLS.filter(t=>t.name.includes('foo')))"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("Run: git grep -il 'lean' -- '*.md'"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"text(await tools.web__run({open:[{ref_id:\"https://example.com/doc\"}]}))"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("WebFetch: https://example.com/doc"));
    feed_json(
        &mut codex,
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"image(await tools.view_image({path:'/tmp/ns.png'}))"}}),
    );
    assert_eq!(codex.activity.as_deref(), Some("View ns.png"));
}

#[test]
fn handles_pi_error_message_and_claude_scheduled_task_fire() {
    let mut pi = Log::default();
    feed_json(
        &mut pi,
        json!({"type":"message","timestamp":"2026-12-04T01:00:05Z","message":{"role":"assistant","stopReason":"error","errorMessage":"429 GoUsageLimitError","content":[]}}),
    );
    assert!(pi.last_stop_error);
    assert_eq!(pi.latest_response.as_deref(), Some("429 GoUsageLimitError"));

    let mut claude = Log::default();
    feed_json(
        &mut claude,
        json!({"type":"system","subtype":"away_summary","content":"Working on CorTeX studio","timestamp":"2026-12-04T01:00:00Z"}),
    );
    assert_eq!(claude.latest_response.as_deref(), Some("Working on CorTeX studio"));
    feed_json(
        &mut claude,
        json!({"type":"system","subtype":"scheduled_task_fire","content":"Claude resuming /loop wakeup","timestamp":"2026-12-04T01:05:00Z"}),
    );
    assert_eq!(claude.activity.as_deref(), Some("Thinking…"));
    assert_eq!(claude.latest_response, None);
    assert!(claude.task.as_ref().is_some_and(|t| t.finished_at.is_none()));
}

#[test]
fn a_prompt_typed_while_claude_works_is_the_latest_request() {
    let queued = |prompt: serde_json::Value, origin: &str| {
        format!(
            "{{\"attachment\":{{\"type\":\"queued_command\",\"prompt\":{prompt},\"origin\":{{\"kind\":\"{origin}\"}}}},\"type\":\"attachment\",\"timestamp\":\"2026-12-04T01:00:01Z\"}}\n"
        )
    };
    let mut claude = Log::default();
    feed_json(
        &mut claude,
        json!({"type":"user","timestamp":"2026-12-04T01:00:00Z","message":{"role":"user","content":"first"}}),
    );
    claude.feed(queued(json!("done"), "task-notification").as_bytes());
    assert_eq!(claude.latest_request.as_deref(), Some("first"));
    let started = claude.task.as_ref().map(|t| t.started_at);
    claude.feed(queued(json!("second"), "human").as_bytes());
    assert_eq!(claude.latest_request.as_deref(), Some("second"));
    claude.feed(queued(json!([{"type":"text","text":"third"}]), "human").as_bytes());
    assert_eq!(claude.latest_request.as_deref(), Some("third"));
    assert_eq!(claude.task.as_ref().map(|t| t.started_at), started, "the same turn");
}

#[test]
fn an_attachment_is_told_by_its_beginning_and_a_prompt_about_one_is_not() {
    use crate::file_state::earlier::is_bloat_record;
    let bloat = |line: &str| is_bloat_record(line.as_bytes());
    assert!(bloat(
        r#"{"parentUuid":"a","attachment":{"type":"skill_listing","content":"x"},"type":"attachment"}"#
    ));
    assert!(bloat(r#"{"type":"attachment","attachment":{"type":"file"}}"#));
    assert!(!bloat(
        r#"{"attachment":{"type":"queued_command","prompt":"x"},"type":"attachment"}"#
    ));
    assert!(!bloat(
        r#"{"type":"user","message":{"role":"user","content":"why \"attachment\":{ ?"}}"#
    ));
}

#[test]
fn a_codex_command_is_read_from_any_kind_of_string() {
    for (args, activity) in [
        ("{cmd:`cargo test`}", "Run: cargo test"),
        ("{ cmd: \"cargo test\" }", "Run: cargo test"),
        ("{\"cmd\":\"cargo test\"}", "Run: cargo test"),
        ("{'cmd' : 'echo \"a\"'}", "Run: echo \"a\""),
        ("{subcmd:\"no\", cmd:\"yes\"}", "Run: yes"),
        ("{cmd:한}", "Running command"),
        ("{cmd}", "Running command"),
    ] {
        let mut codex = Log::default();
        let input = format!("await tools.exec_command({args})");
        feed_json(
            &mut codex,
            json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":input}}),
        );
        assert_eq!(codex.activity.as_deref(), Some(activity), "{args}");
    }
}
