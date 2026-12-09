use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::http_util::percent_decode;
use super::input::{idle_refusal, input_refusal, reported_input, runs_session};
use super::scan::{Session, session_json};
use super::seen::{IdleSettle, stop_fingerprint, sync_seen};
use super::subproc::output_within;
use crate::{procs, tmux};

#[test]
fn decode() {
    assert_eq!(percent_decode("%2562"), "%62");
    assert_eq!(percent_decode("a+b%"), "a b%");
    assert_eq!(percent_decode("%251&%EC%95%88"), "%1&안");
    assert_eq!(percent_decode("%+5%-1%zz%4"), "% 5%-1%zz%4", "signs are not hex digits");
}

#[test]
fn subprocess_output_is_collected_and_a_hung_child_is_killed() {
    let sh = |script: &str| {
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-c", script]).stdin(std::process::Stdio::null());
        command
    };
    // More than a pipe buffer on both streams: both must be drained while waiting.
    let out = output_within(
        &mut sh("head -c 200000 /dev/zero; head -c 200000 /dev/zero >&2; exit 3"),
        Duration::from_secs(10),
    )
    .unwrap();
    assert_eq!(
        (out.status.code(), out.stdout.len(), out.stderr.len()),
        (Some(3), 200_000, 200_000)
    );
    let started = Instant::now();
    let error = output_within(&mut sh("exec sleep 30"), Duration::from_millis(100)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the child was killed, not awaited"
    );
    // The child exits at once but leaves a descendant holding its stdout.
    let started = Instant::now();
    let out = output_within(&mut sh("echo ready; sleep 30 & exit 0"), Duration::from_secs(10)).unwrap();
    assert_eq!(out.stdout, b"ready\n");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "an inherited pipe is not awaited"
    );
}

fn test_pane(id: &str) -> tmux::Pane {
    tmux::Pane {
        id: id.into(),
        session: "s".into(),
        session_id: "$1".into(),
        window: "0".into(),
        window_name: "w".into(),
        pane: "0".into(),
        top: 0,
        left: 0,
        pid: 1,
        path: "/tmp".into(),
        title: String::new(),
        bell: 0,
    }
}

fn test_session(pane: &str, agent: Option<procs::Agent>, kind: Option<&'static str>, since: u64) -> Session {
    Session {
        pane: test_pane(pane),
        pid: 1,
        agent,
        ext_agent: None,
        cwd: "/tmp".into(),
        branch: None,
        started: None,
        state: kind.map(|k| crate::file_state::State {
            kind: k,
            since,
            approx: false,
            source: "test",
            session_id: None,
        }),
        latest_request: None,
        latest_response: Some("done".into()),
        activity: None,
        task: None,
        pending_questions: 0,
        input_clear: None,
        bell: 0,
    }
}

#[test]
fn seen_tracks_stopped_agents_and_resets_on_resume() {
    let mut seen = HashMap::new();
    let shell = test_session("%0", None, None, 0);
    let working = test_session("%1", Some(procs::Agent::Claude), Some("working"), 10);
    let stopped = test_session("%2", Some(procs::Agent::Codex), Some("idle"), 20);
    assert!(stop_fingerprint(&shell).is_none());
    assert!(stop_fingerprint(&working).is_none());
    let fp = stop_fingerprint(&stopped).expect("stopped agent has fingerprint");
    let empty = HashSet::new();
    assert_eq!(session_json(&stopped, &seen, &empty)["unseen"], true);
    seen.insert("%2".into(), fp);
    assert_eq!(session_json(&stopped, &seen, &empty)["unseen"], false);
    // Resuming work clears seen so the next stop is unseen again.
    let resumed = test_session("%2", Some(procs::Agent::Codex), Some("working"), 30);
    assert!(sync_seen(&mut seen, &[resumed]));
    let stopped_again = test_session("%2", Some(procs::Agent::Codex), Some("idle"), 40);
    assert_eq!(session_json(&stopped_again, &seen, &empty)["unseen"], true);
    // Synthetic `codex_title` timestamps must not re-trigger unseen after ack.
    let mut title_a = test_session("%3", Some(procs::Agent::Codex), Some("idle"), 100);
    title_a.state.as_mut().unwrap().source = "codex_title";
    let mut title_b = test_session("%3", Some(procs::Agent::Codex), Some("idle"), 200);
    title_b.state.as_mut().unwrap().source = "codex_title";
    assert_eq!(stop_fingerprint(&title_a), stop_fingerprint(&title_b));
}

#[test]
fn idle_settle_debounces_brief_working_to_idle_flashes() {
    // Idle debounce suppresses the blue dot during brief working -> idle flashes.
    let seen = HashMap::new();
    let mut settle = IdleSettle::default();
    let t0 = Instant::now();
    let w = test_session("%3", Some(procs::Agent::Codex), Some("working"), 50);
    let i = test_session("%3", Some(procs::Agent::Codex), Some("idle"), 60);
    assert!(settle.update(&[w], t0).is_empty());
    let s1 = settle.update(std::slice::from_ref(&i), t0 + Duration::from_millis(100));
    assert!(s1.contains("%3"));
    assert_eq!(session_json(&i, &seen, &s1)["unseen"], false);
    let s2 = settle.update(std::slice::from_ref(&i), t0 + Duration::from_millis(3700));
    assert!(!s2.contains("%3"));
    assert_eq!(session_json(&i, &seen, &s2)["unseen"], true);
}

#[test]
fn bell_bypasses_idle_settle_and_marks_solo_shells_unseen() {
    let mut seen = HashMap::new();
    let mut settle = IdleSettle::default();
    let t0 = Instant::now();

    // Agent rings bell as it finishes -> bypasses 3.5s settle delay immediately.
    let w = test_session("%4", Some(procs::Agent::Claude), Some("working"), 50);
    let mut i = test_session("%4", Some(procs::Agent::Claude), Some("idle"), 60);
    i.bell = 1;
    assert!(settle.update(&[w], t0).is_empty());
    let settling = settle.update(std::slice::from_ref(&i), t0 + Duration::from_millis(100));
    assert!(!settling.contains("%4"));
    assert_eq!(session_json(&i, &seen, &settling)["unseen"], true);

    // Solo shell pane with bell > 0 lights up unseen, clears on ack, and re-triggers on next bell.
    let mut shell = test_session("%5", None, None, 0);
    assert!(stop_fingerprint(&shell).is_none());
    shell.bell = 1;
    let fp1 = stop_fingerprint(&shell).expect("belled shell has fingerprint");
    assert_eq!(session_json(&shell, &seen, &HashSet::new())["unseen"], true);
    seen.insert("%5".into(), fp1);
    assert_eq!(session_json(&shell, &seen, &HashSet::new())["unseen"], false);
    shell.bell = 2;
    assert_eq!(session_json(&shell, &seen, &HashSet::new())["unseen"], true);
}

#[test]
fn expected_session_matches_only_the_agent_session_in_that_pane() {
    let mut agent = test_session("%1", Some(procs::Agent::Claude), Some("idle"), 10);
    agent.state.as_mut().unwrap().session_id = Some("abc".into());
    // The CLI exited: the same pane is a shell again, whatever was last known about it.
    let mut shell = test_session("%2", None, Some("idle"), 10);
    shell.state.as_mut().unwrap().session_id = Some("abc".into());
    let unidentified = test_session("%3", Some(procs::Agent::Codex), None, 0);
    // A new CLI with no transcript yet, reported with the previous session of its directory.
    let mut guessed = test_session("%5", Some(procs::Agent::Codex), Some("idle"), 10);
    guessed.state.as_mut().unwrap().session_id = Some("abc".into());
    guessed.state.as_mut().unwrap().approx = true;
    let sessions = [agent, shell, unidentified, guessed];
    assert!(runs_session(&sessions, "%1", "abc"));
    let refused = [
        ("%1", "abd"),
        ("%1", ""),
        ("%2", "abc"),
        ("%3", "abc"),
        ("%4", "abc"),
        ("%5", "abc"),
    ];
    for (pane, expected) in refused {
        assert!(!runs_session(&sessions, pane, expected), "{pane} {expected}");
    }
}

#[test]
fn only_an_idle_agent_without_a_pending_question_takes_a_new_message() {
    let idle = test_session("%1", Some(procs::Agent::Claude), Some("idle"), 10);
    let working = test_session("%2", Some(procs::Agent::Claude), Some("working"), 10);
    let approving = test_session("%3", Some(procs::Agent::Codex), Some("needs_you"), 10);
    let mut asking = test_session("%4", Some(procs::Agent::Claude), Some("idle"), 10);
    asking.pending_questions = 1;
    let mut guessed = test_session("%5", Some(procs::Agent::Codex), Some("idle"), 10);
    guessed.state.as_mut().unwrap().approx = true;
    let unknown = test_session("%6", Some(procs::Agent::Codex), None, 0);
    let shell = test_session("%7", None, Some("idle"), 10);
    let sessions = [idle, working, approving, asking, guessed, unknown, shell];
    assert_eq!(idle_refusal(&sessions, "%1"), None);
    for (pane, why) in [
        ("%2", "agent is not idle"),
        ("%3", "agent is not idle"),
        ("%4", "agent waits for an answer"),
        ("%5", "agent state is a guess"),
        ("%6", "agent state is unknown"),
        ("%7", "pane does not run an agent"),
        ("%8", "pane does not run an agent"),
    ] {
        assert_eq!(idle_refusal(&sessions, pane), Some(why), "{pane}");
    }
}

#[test]
fn input_is_taken_only_when_the_adapter_reports_it_clear() {
    assert_eq!(input_refusal(Some(true)), None);
    assert_eq!(input_refusal(Some(false)), Some("agent input is not clear"));
    assert_eq!(
        input_refusal(None),
        Some("agent does not report whether its input is clear")
    );
}

#[test]
fn an_external_agent_speaks_for_its_own_input() {
    let screen = tmux::Screen {
        cursor: tmux::Cursor::default(),
        text: "any prompt".into(),
        width: 80,
        height: 1,
        mouse: false,
        mode: String::new(),
    };
    let external = |pane: &str, clear: Option<bool>| {
        let mut s = test_session(pane, None, Some("idle"), 10);
        s.ext_agent = Some("some-agent".into());
        s.input_clear = clear;
        s
    };
    let sessions = [
        external("%1", Some(true)),
        external("%2", Some(false)),
        external("%3", None),
    ];
    for (pane, clear) in [("%1", Some(true)), ("%2", Some(false)), ("%3", None), ("%4", None)] {
        assert_eq!(reported_input(&sessions, pane, &screen), clear, "{pane}");
    }
    // With its session and exactness reported, the same guards admit it as a built-in.
    let mut vouched = external("%5", Some(true));
    vouched.state.as_mut().unwrap().session_id = Some("s-1".into());
    let mut guessed = external("%6", Some(true));
    guessed.state.as_mut().unwrap().session_id = Some("s-1".into());
    guessed.state.as_mut().unwrap().approx = true;
    let sessions = [vouched, guessed];
    assert!(runs_session(&sessions, "%5", "s-1") && idle_refusal(&sessions, "%5").is_none());
    assert!(!runs_session(&sessions, "%6", "s-1") && idle_refusal(&sessions, "%6").is_some());
}

fn contract_session() -> Session {
    let mut s = test_session("%9", Some(procs::Agent::Claude), Some("working"), 1_700_000_000_000);
    s.pane.session = "work".into();
    s.pane.session_id = "$2".into();
    s.pane.window = "1".into();
    s.pane.window_name = "editor".into();
    s.pane.pane = "2".into();
    s.pane.top = 10;
    s.pane.left = 80;
    s.pane.pid = 42;
    s.pane.path = "/repo".into();
    s.pid = 42;
    s.cwd = "/repo".into();
    s.latest_request = Some("fix bug".into());
    s.latest_response = Some("fixed".into());
    s.activity = Some("Edit main.rs".into());
    s.task = Some(crate::file_state::Task {
        started_at: 1_700_000_000_000,
        finished_at: None,
    });
    s.pending_questions = 1;
    s
}

const REQUIRED_SESSION_KEYS: &[&str] = &[
    "pane",
    "target",
    "tmux_session",
    "window_index",
    "window_name",
    "pane_index",
    "position",
    "agent",
    "cwd",
    "branch",
    "state",
    "state_at",
    "state_approx",
    "unseen",
    "task",
    "pending_questions",
    "latest_request",
    "latest_response",
    "activity",
];

const REQUIRED_SCREEN_KEYS: &[&str] = &["cursor", "text", "width", "height", "mouse", "mode"];

#[test]
fn api_schema_contract_matches_frontend_protocol() {
    let s = contract_session();
    let row = session_json(&s, &HashMap::new(), &HashSet::new());
    let obj = row.as_object().expect("session_json is object");
    for key in REQUIRED_SESSION_KEYS {
        assert!(obj.contains_key(*key), "missing required /api/sessions key: {key}");
    }
    let screen = serde_json::to_value(tmux::Screen {
        cursor: tmux::Cursor {
            x: 4,
            y: 2,
            visible: true,
        },
        text: "hi".into(),
        width: 80,
        height: 24,
        mouse: true,
        mode: String::new(),
    })
    .unwrap();
    let sobj = screen.as_object().expect("Screen is object");
    for key in REQUIRED_SCREEN_KEYS {
        assert!(sobj.contains_key(*key), "missing required /api/screen key: {key}");
    }
}

#[test]
fn keys_from_a_non_browser_client_do_not_hold_back_push() {
    use super::routes::shows_user_presence as presence;
    assert!(presence("/api/keys", true));
    assert!(!presence("/api/keys", false));
    assert!(presence("/api/seen", false));
    assert!(!presence("/api/settings", true));
}
