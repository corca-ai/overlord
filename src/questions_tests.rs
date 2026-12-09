use super::*;
use serde_json::json;

fn ask(name: &str, id: &str, n: usize) -> Value {
    json!({"type":"response_item","payload":{"type":"function_call","name":name,"call_id":id,"arguments":json!({"questions":(0..n).map(|i| json!({"title":format!("Question {i}")})).collect::<Vec<_>>()} ).to_string()}})
}

fn output(id: &str, value: Value) -> Value {
    json!({"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":value.to_string()}})
}

fn reply(id: &str, index: usize) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("{OPEN}{}{CLOSE}",json!([{"answer":"실제 답변","questionItemId":json!(["request_user_input_async",id,index]).to_string()}]))}]}})
}

#[test]
fn async_ack_and_continued_work_keep_questions_open_until_every_answer() {
    let mut q = Questions::default();
    q.observe(&ask("request_user_input_async", "one", 2));
    assert_eq!(q.count(), 2);
    q.observe(&output("one", json!({"accepted":true})));
    q.observe(&json!({"type":"event_msg","payload":{"type":"task_complete"}}));
    assert_eq!(q.count(), 2);
    q.observe(&reply("other", 0));
    assert_eq!(q.count(), 2);
    q.observe(&reply("one", 0));
    q.observe(&ask("request_user_input_async", "one", 2));
    q.observe(&reply("one", 0));
    assert_eq!(q.count(), 1);
    q.observe(&reply("one", 1));
    q.observe(&ask("request_user_input_async", "one", 2));
    assert_eq!(q.count(), 0);
}

#[test]
fn plain_option_answers_and_new_turns_do_not_leave_stale_attention() {
    let mut q = Questions::default();
    q.observe(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"old"}}));
    q.observe(&ask("request_user_input_async", "old-notice", 1));
    q.observe(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"current"}}));
    assert_eq!(q.count(), 0, "new user turn supersedes an old unanswered notice");
    let mut unturned = Questions::default();
    unturned.observe(&ask("request_user_input_async", "mid-turn", 1));
    assert_eq!(unturned.count(), 1);
    unturned.observe(&json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"next"}}));
    assert_eq!(unturned.count(), 0);
    let question = json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","call_id":"device","arguments":json!({"questions":[{"title":"Device?","options":["iPhone","iPad","Mac"]}]}).to_string()}});
    q.observe(&question);
    assert_eq!(q.count(), 1);
    q.observe(&json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"another issue"}]}}));
    assert_eq!(q.count(), 1);
    let answer = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":" ipad "}]}});
    q.observe(&answer);
    assert_eq!(q.count(), 0);
}

#[test]
fn from_history_resolves_plain_option_answers() {
    let question = json!({"type":"response_item","payload":{"type":"function_call","name":"request_user_input_async","call_id":"device","arguments":json!({"questions":[{"title":"Device?","options":["iPhone","iPad","Mac"]}]}).to_string()}});
    let answer = json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":" ipad "}]}});
    let path = std::env::temp_dir().join(format!("overlord-question-answer-{}.jsonl", std::process::id()));
    let body = [
        json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"current"}}),
        question,
        answer,
    ]
    .iter()
    .map(|v| v.to_string() + "\n")
    .collect::<String>();
    std::fs::write(&path, body).unwrap();
    let mut f = File::open(&path).unwrap();
    let len = f.metadata().unwrap().len();
    assert_eq!(Questions::from_history(&mut f, len).unwrap().count(), 0);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn blocking_answers_failures_and_reordered_replies() {
    let mut q = Questions::default();
    q.observe(&ask("functions.request_user_input", "sync", 1));
    q.observe(&output("sync", json!({"answers":{"x":{"answers":["yes"]}}})));
    assert_eq!(q.count(), 0);
    q.observe(&ask("request_user_input_async", "bad", 1));
    q.observe(&output("bad", json!({"accepted":false})));
    assert_eq!(q.count(), 0);
    q.observe(&reply("early", 0));
    q.observe(&ask("request_user_input_async", "early", 1));
    assert_eq!(q.count(), 0);
    q.observe(&ask("send_user_message", "question", 1));
    assert_eq!(q.count(), 1);
    q.observe(&json!({"type":"event_msg","payload":{"type":"turn_aborted"}}));
    assert_eq!(q.count(), 0);
}

#[test]
fn reply_preview_shows_only_human_answers_and_hides_broken_control_envelopes() {
    assert_eq!(reply_text("ordinary request"), None);
    let text = format!(
        "{OPEN}{}{CLOSE}",
        json!([{"answer":"첫 번째 답변"},{"answer":"두 번째 답변"}])
    );
    assert_eq!(reply_text(&text), Some(Some("첫 번째 답변 · 두 번째 답변".into())));
    assert_eq!(reply_text(&format!("{OPEN}broken")), Some(None));
}

#[test]
fn claude_ask_user_question_tracks_and_resolves_on_result_or_interrupt() {
    let mut q = Questions::default();
    q.observe(&json!({
        "type": "assistant",
        "message": {
            "role": "assistant",
            "content": [{"type": "tool_use", "id": "toolu_1", "name": "AskUserQuestion", "input": {"questions": [{"question": "Deploy now?"}]}}]
        }
    }));
    assert_eq!(q.count(), 1);
    assert_eq!(q.first_prompt(), Some("Deploy now?"));
    q.observe(&json!({
        "type": "user",
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "yes"}]}
    }));
    assert_eq!(q.count(), 0);
    q.observe(&json!({
        "type": "assistant",
        "message": {
            "role": "assistant",
            "content": [{"type": "tool_use", "id": "toolu_2", "name": "AskUserQuestion", "input": {"questions": [{"question": "Proceed?"}]}}]
        }
    }));
    assert_eq!(q.count(), 1);
    q.observe(&json!({"type": "user", "message": {"role": "user", "content": "[Request interrupted by user]"}}));
    assert_eq!(q.count(), 0);
}
