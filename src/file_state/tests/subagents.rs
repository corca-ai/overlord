use super::super::subagents::at_work;
use super::claude_user_event;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn agent_says(stop: &str, block: &str) -> Value {
    json!({ "type": "assistant", "isSidechain": true,
        "message": { "stop_reason": stop, "content": [{ "type": block }] } })
}

fn write(session: &Path, agent: &str, records: &[Value]) {
    let dir = session.with_extension("").join("subagents");
    std::fs::create_dir_all(&dir).unwrap();
    let lines = records.iter().map(|r| format!("{r}\n")).collect::<String>();
    std::fs::write(dir.join(format!("agent-{agent}.jsonl")), lines).unwrap();
}

fn session(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("overlord-subagents-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("session.jsonl")
}

#[test]
fn an_agent_is_at_work_until_its_turn_ends() {
    let session = session("turns");
    let later = SystemTime::now() + Duration::from_secs(60);
    assert!(!at_work(&session, later), "no agents at all");

    let request = claude_user_event("00", "look into it");
    write(&session, "done", &[request.clone(), agent_says("end_turn", "text")]);
    let stopped = claude_user_event("09", "[Request interrupted by user for tool use]");
    write(&session, "stopped", &[agent_says("tool_use", "tool_use"), stopped]);
    assert!(!at_work(&session, later));
    assert!(
        at_work(&session, SystemTime::now()),
        "the session has yet to pick it up"
    );

    // Other records may follow; the last one of the conversation counts.
    let running = [agent_says("tool_use", "tool_use"), json!({ "type": "api-request" })];
    write(&session, "running", &running);
    assert!(at_work(&session, later));
    assert!(
        !at_work(&session, later + Duration::from_secs(2 * 60 * 60)),
        "long silent"
    );

    write(&session, "running", &[request, agent_says("end_turn", "thinking")]);
    assert!(at_work(&session, later), "the answer is still to come");
    let result = json!({ "type": "user", "message": { "content": "x".repeat(200 * 1024) } });
    write(&session, "running", &[agent_says("end_turn", "text"), result]);
    assert!(at_work(&session, later), "in the middle of a large tool result");
    std::fs::remove_dir_all(session.parent().unwrap()).unwrap();
}
