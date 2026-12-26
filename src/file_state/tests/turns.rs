//! Turns whose end is not what it looks like, as a whole scan sees them.
use crate::file_state::Tracker;
use crate::file_state::log::Log;
use crate::file_state::sessions::home;
use crate::file_state::watch::TRANSCRIPT;
use crate::procs::{self, Agent};
use serde_json::{Value, json};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, SystemTime};

fn write(path: &Path, lines: &[Value]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
}

/// A process that stands for an agent, and holds its transcript open.
struct Program(Child);

impl Program {
    fn start(open: Option<&Path>) -> Self {
        let mut command = Command::new("sleep");
        if let Some(path) = open {
            command.stdin(File::open(path).unwrap());
        }
        let program = Self(command.arg("60").spawn().unwrap());
        if let Some(path) = open {
            // It writes what it holds, so that is never older than itself.
            let file = File::options().append(true).open(path).unwrap();
            file.set_modified(SystemTime::now()).unwrap();
        }
        program
    }

    fn pid(&self) -> i32 {
        i32::try_from(self.0.id()).unwrap()
    }

    fn look(&self, tracker: &mut Tracker, agent: Agent) -> Option<&'static str> {
        let pane = (self.pid(), agent, "/repo".to_string(), String::new());
        tracker.scan(&[pane]).remove(0).state.map(|state| state.kind)
    }

    fn state(&self, agent: Agent) -> Option<&'static str> {
        self.look(&mut Tracker::default(), agent)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn pi_message(role: &str, time: &str, stop: &str) -> Value {
    let message = json!({"role": role, "content": [{"type": "text", "text": "x"}], "stopReason": stop});
    json!({"type": "message", "timestamp": format!("2026-12-02T01:{time}Z"), "message": message})
}

fn pi_session(name: &str) -> (PathBuf, Vec<Value>) {
    let path = home("", ".pi/agent").join(format!("sessions/repo/2026_{name}.jsonl"));
    let header = json!({"type": "session", "id": name, "cwd": "/repo"});
    (path, vec![header, pi_message("user", "00:00", "")])
}

#[test]
fn an_error_that_pi_recovers_from_does_not_end_the_turn() {
    let (path, mut lines) = pi_session("retry");
    for (role, time, stop, state) in [
        ("assistant", "00:05", "error", "error"),
        ("assistant", "00:15", "toolUse", "working"),
        ("toolResult", "00:20", "", "working"),
        ("assistant", "09:00", "stop", "idle"),
    ] {
        lines.push(pi_message(role, time, stop));
        write(&path, &lines);
        assert_eq!(Program::start(Some(&path)).state(Agent::Pi), Some(state), "{time}");
    }
}

#[test]
fn a_turn_cut_short_by_the_end_of_its_process_is_over() {
    let (pi, lines) = pi_session("killed");
    write(&pi, &lines);
    let codex = crate::state_file("codex").join("rollout-killed.jsonl");
    let header = json!({"type": "session_meta", "payload": {"id": "z", "cwd": "/repo", "source": "cli"}});
    let begun = json!({"type": "task_started", "turn_id": "t"});
    let begun = json!({"type": "event_msg", "timestamp": "2026-12-02T01:00:00Z", "payload": begun});
    write(&codex, &[header, begun]);
    for (path, agent) in [(pi, Agent::Pi), (codex, Agent::Codex)] {
        let resumed = Program::start(Some(&path));
        assert_eq!(resumed.state(agent), Some("working"), "a turn of its own");
        let earlier = SystemTime::now() - Duration::from_secs(60);
        File::options()
            .append(true)
            .open(&path)
            .unwrap()
            .set_modified(earlier)
            .unwrap();
        assert_eq!(resumed.state(agent), Some("idle"));
    }
}

/// The present in RFC 3339.
fn now() -> String {
    let out = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().into()
}

#[test]
fn a_stop_hook_may_still_send_the_agent_back_to_work() {
    let program = Program::start(None);
    let pid = program.pid();
    let born = procs::bsd_info(pid).unwrap().start_secs * 1000;
    let status = json!({"pid": pid, "sessionId": "hook", "startedAt": born, "status": "busy", "statusUpdatedAt": born});
    write(&home("", ".claude").join(format!("sessions/{pid}.json")), &[status]);
    let log = home("", ".claude").join("projects/repo/hook.jsonl");
    let answer = json!({"role": "assistant", "stop_reason": "end_turn", "content": [{"type": "text", "text": "done"}]});
    write(
        &log,
        &[
            json!({"type": "user", "timestamp": now(), "message": {"role": "user", "content": "go"}}),
            json!({"type": "assistant", "timestamp": now(), "message": answer}),
        ],
    );
    let mut tracker = Tracker::default();
    assert_eq!(program.look(&mut tracker, Agent::Claude), Some("working"));
    let watched = tracker.watched([(pid, Agent::Claude)].into_iter());
    let gap = watched.into_iter().find(|(path, _)| *path == log).map(|(_, gap)| gap);
    assert_eq!(gap, Some(TRANSCRIPT), "the state is told by another file");
}

#[test]
fn a_sub_agent_of_codex_is_neither_read_nor_watched() {
    let path = crate::state_file("codex").join("rollout-sub.jsonl");
    let source = json!({"subagent": {"thread_spawn": {}}});
    let header = json!({"type": "session_meta", "payload": {"id": "s", "cwd": "/repo", "source": source}});
    let task = json!({"type": "event_msg", "timestamp": "2026-12-02T01:00:00Z", "payload": {"type": "task_started"}});
    write(&path, &[header, task]);
    let mut log = Log::default();
    log.refresh(&path).unwrap();
    assert!(log.is_subagent() && log.task.is_none());
    let program = Program::start(Some(&path));
    let mut tracker = Tracker::default();
    assert_eq!(program.look(&mut tracker, Agent::Codex), None);
    let mut watched = tracker.watched([(program.pid(), Agent::Codex)].into_iter()).into_iter();
    assert!(watched.all(|(file, _)| file != path));
}
