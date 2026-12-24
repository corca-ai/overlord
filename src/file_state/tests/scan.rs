//! From the files an agent leaves behind to the state shown in the list.

use crate::file_state::sessions::home;
use crate::file_state::{Observation, Tracker};
use crate::procs::{self, Agent};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::Path;
use std::process::{Child, Command};

/// A program that runs for as long as the test needs an agent, with a file open.
struct Program(Child);

impl Program {
    fn start(open: Option<&Path>) -> Self {
        let mut command = Command::new("sleep");
        if let Some(path) = open {
            command.stdin(File::open(path).unwrap());
        }
        Self(command.arg("60").spawn().unwrap())
    }

    fn pid(&self) -> i32 {
        i32::try_from(self.0.id()).unwrap()
    }

    fn started(&self) -> u64 {
        procs::bsd_info(self.pid()).unwrap().start_secs * 1000
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn write(path: &Path, lines: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    fs::write(path, text).unwrap();
}

fn observe(agents: &[(&Program, Agent)]) -> Vec<Observation> {
    let panes: Vec<_> = agents
        .iter()
        .map(|(p, a)| (p.pid(), *a, "/repo".to_string(), String::new()))
        .collect();
    Tracker::default().scan(&panes)
}

fn kind(seen: &Observation) -> Option<&'static str> {
    seen.state.as_ref().map(|s| s.kind)
}

#[test]
fn a_claude_session_is_read_from_its_status_and_its_transcript() {
    let program = Program::start(None);
    let status = home("", ".claude").join(format!("sessions/{}.json", program.pid()));
    let session = |state: &str, started: u64| json!({"pid": program.pid(), "sessionId": "one", "startedAt": started, "status": state, "statusUpdatedAt": started + 5000});
    let transcript = home("", ".claude").join("projects/repo/one.jsonl");
    write(
        &transcript,
        &[
            json!({"type":"user","timestamp":"2026-12-02T01:00:00Z","cwd":"/repo","message":{"role":"user","content":"Fix it"}}),
        ],
    );
    for (status_word, shown) in [("busy", "working"), ("idle", "idle"), ("waiting", "needs_you")] {
        write(&status, &[session(status_word, program.started())]);
        let seen = observe(&[(&program, Agent::Claude)]).remove(0);
        assert_eq!(
            (kind(&seen), seen.latest_request.as_deref()),
            (Some(shown), Some("Fix it"))
        );
    }
    // The file of a program that had the same number before a restart.
    write(&status, &[session("busy", program.started() - 60_000)]);
    assert_eq!(kind(&observe(&[(&program, Agent::Claude)])[0]), None);
}

fn rollout(name: &str, cwd: &str) -> std::path::PathBuf {
    let path = crate::state_file("codex").join(format!("rollout-{name}.jsonl"));
    write(
        &path,
        &[
            json!({"type":"session_meta","payload":{"id":name,"cwd":cwd,"source":"cli"}}),
            json!({"type":"event_msg","timestamp":"2026-12-04T01:00:00Z","payload":{"type":"task_started","turn_id":"t1"}}),
        ],
    );
    path
}

#[test]
fn two_codex_sessions_in_one_folder_are_told_apart_by_the_file_they_hold() {
    let (busy, done) = (rollout("a", "/repo"), rollout("b", "/repo"));
    let mut text = fs::read_to_string(&done).unwrap();
    text += &json!({"type":"event_msg","timestamp":"2026-12-04T01:01:00Z","payload":{"type":"task_complete","turn_id":"t1"}}).to_string();
    fs::write(&done, text + "\n").unwrap();
    let (first, second) = (Program::start(Some(&busy)), Program::start(Some(&done)));
    let seen = observe(&[(&first, Agent::Codex), (&second, Agent::Codex)]);
    assert_eq!((kind(&seen[0]), kind(&seen[1])), (Some("working"), Some("idle")));
}

#[test]
fn a_pi_session_is_found_through_what_its_bridge_wrote() {
    let program = Program::start(None);
    let bridge = crate::state_file("pi").join(format!("{}.json", program.pid()));
    let wrote = |started: u64| json!({"pid": program.pid(), "started_at": started, "session_id": "pi-1", "latest_request": "Dig"});
    write(&bridge, &[wrote(program.started())]);
    let seen = observe(&[(&program, Agent::Pi)]).remove(0);
    assert_eq!(
        (kind(&seen), seen.latest_request.as_deref()),
        (None, Some("Dig")),
        "no transcript yet"
    );
    write(
        &home("", ".pi/agent").join("sessions/repo/2026_pi-1.jsonl"),
        &[
            json!({"type":"session","id":"pi-1","cwd":"/repo","timestamp":"2026-12-04T01:00:00Z"}),
            json!({"type":"message","timestamp":"2026-12-04T01:00:01Z","message":{"role":"user","content":"Dig"}}),
        ],
    );
    assert_eq!(kind(&observe(&[(&program, Agent::Pi)])[0]), Some("working"));
    write(&bridge, &[wrote(program.started() - 60_000)]);
    assert_eq!(observe(&[(&program, Agent::Pi)])[0].latest_request, None);
}

#[test]
fn nothing_is_said_about_a_program_that_left_no_files() {
    let program = Program::start(None);
    for agent in [Agent::Claude, Agent::Codex, Agent::Pi] {
        assert_eq!(kind(&observe(&[(&program, agent)])[0]), None);
    }
}
