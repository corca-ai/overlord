//! From the files an agent leaves behind to the state shown in the list.

use crate::file_state::sessions::home;
use crate::file_state::{Observation, Tracker};
use crate::procs::{self, Agent};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::Path;
use std::process::{Child, Command};
use std::time::SystemTime;

/// A program that runs for as long as the test needs an agent, with a file open.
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

/// The files of a conversation sent to the background: the pane's still says busy.
fn parked(program: &Program, job: &str) -> std::path::PathBuf {
    let sessions = home("", ".claude").join("sessions");
    let at = program.started();
    write(
        &sessions.join(format!("{}.json", program.pid())),
        &[
            json!({"pid": program.pid(), "sessionId": format!("{job}-old"), "startedAt": at, "status": "busy", "statusUpdatedAt": at + 1000, "parkedJobId": job}),
        ],
    );
    for (id, request) in [(format!("{job}-old"), "Before"), (format!("{job}-new"), "After")] {
        write(
            &home("", ".claude").join(format!("projects/repo/{id}.jsonl")),
            &[
                json!({"type":"user","timestamp":"2026-12-02T01:00:00Z","message":{"role":"user","content":request}}),
                json!({"type":"assistant","timestamp":"2026-12-02T01:00:09Z","message":{"role":"assistant","stop_reason":"tool_use","content":[]}}),
            ],
        );
    }
    sessions
}

#[test]
fn a_conversation_in_the_background_is_as_its_own_process_says() {
    let (pane, worker) = (Program::start(None), Program::start(None));
    let sessions = parked(&pane, "job1");
    let file = sessions.join(format!("{}.json", worker.pid()));
    for (status, shown) in [("idle", "idle"), ("busy", "working"), ("waiting", "needs_you")] {
        write(
            &file,
            &[
                json!({"pid": worker.pid(), "sessionId": "job1-new", "startedAt": worker.started(), "status": status, "statusUpdatedAt": worker.started() + 5000, "jobId": "job1"}),
            ],
        );
        let mut tracker = Tracker::default();
        let seen = tracker
            .scan(&[(pane.pid(), Agent::Claude, "/repo".into(), String::new())])
            .remove(0);
        assert_eq!(
            (kind(&seen), seen.latest_request.as_deref()),
            (Some(shown), Some("After"))
        );
        assert!(
            tracker
                .watched(std::iter::empty())
                .iter()
                .any(|(path, _)| *path == file)
        );
    }
}

#[test]
fn a_conversation_whose_background_process_ended_is_not_at_work() {
    let pane = Program::start(None);
    parked(&pane, "job2");
    assert_eq!(
        kind(&observe(&[(&pane, Agent::Claude)])[0]),
        Some("idle"),
        "nothing known"
    );
    write(
        &home("", ".claude").join("jobs/job2/state.json"),
        &[json!({"state": "done", "sessionId": "job2-new", "updatedAt": "2099-12-26T10:38:19.538Z"})],
    );
    let seen = observe(&[(&pane, Agent::Claude)]).remove(0);
    assert_eq!(
        (kind(&seen), seen.latest_request.as_deref()),
        (Some("idle"), Some("After"))
    );
    // The pane's own process wrote a status since: it goes on by itself.
    write(
        &home("", ".claude").join("jobs/job2/state.json"),
        &[json!({"state": "done", "sessionId": "job2-new", "updatedAt": "2020-12-26T10:38:19.538Z"})],
    );
    assert_eq!(kind(&observe(&[(&pane, Agent::Claude)])[0]), Some("working"));
}

#[test]
fn a_claude_that_restarted_in_place_is_known_by_the_birth_of_its_process() {
    let program = Program::start(None);
    let status = home("", ".claude").join(format!("sessions/{}.json", program.pid()));
    let birth = Command::new("ps")
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .args(["-o", "lstart=", "-p", &program.pid().to_string()])
        .output()
        .unwrap();
    let birth = String::from_utf8(birth.stdout).unwrap();
    let later = program.started() + 3_600_000;
    let session = |born: &str| json!({"pid": program.pid(), "sessionId": "again", "startedAt": later, "procStart": born, "status": "busy", "statusUpdatedAt": later});
    write(&status, &[session(birth.trim())]);
    assert_eq!(kind(&observe(&[(&program, Agent::Claude)])[0]), Some("working"));
    write(&status, &[session("Wed Dec 23 21:05:27 2020")]);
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
