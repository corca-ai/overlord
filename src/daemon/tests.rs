use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::http_util::percent_decode;
use super::input::{idle_refusal, runs_session};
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
        recent_links: Vec::new(),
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

/// The same rule where requests arrive: the origin check, the route and the headers.
mod preview_requests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    use tiny_http::{HTTPVersion, Header, Method, Request, TestRequest};

    use super::super::http_util::header;
    use super::super::preview_caps::{Capabilities, new_view_key};
    use super::super::scan::ScanCache;
    use super::super::seen::IdleSettle;
    use super::super::{Config, Http, peer};

    const HOST: &str = "127.0.0.1:7377";
    const NULL: (&str, &str) = ("Origin", "null");
    const NAVIGATE: (&str, &str) = ("Sec-Fetch-Mode", "navigate");

    fn http() -> Http {
        Http {
            cfg: Config {
                listen: HOST.into(),
                name: "test".into(),
                peers: Vec::new(),
            },
            states: Arc::new(Mutex::new(crate::file_state::Tracker::default())),
            scan_cache: Mutex::new(ScanCache::default()),
            scan_flight: Mutex::new(()),
            seen: Mutex::new(HashMap::new()),
            idle_settle: Mutex::new(IdleSettle::default()),
            input: Mutex::new(VecDeque::new()),
            prefix: Mutex::new(HashMap::new()),
            quotas: Arc::new(Mutex::new(serde_json::Value::Null)),
            tailnet_cache: Mutex::new(None),
            allowed_hosts: [HOST.to_string()].into(),
            allowed_origins: [format!("http://{HOST}")].into(),
            access: peer::Access::from_env(HOST),
            preview_caps: Capabilities::default(),
        }
    }

    /// The answer to a GET as it is sent: status line, headers and body.
    fn get(http: &Http, path: &str, headers: &[(&str, &str)]) -> String {
        let mut request = TestRequest::new().with_path(path);
        for (name, value) in [("Host", HOST)].iter().chain(headers) {
            request = request.with_header(Header::from_bytes(*name, *value).unwrap());
        }
        let mut request: Request = request.into();
        let origin = header(&request, "Origin").map(str::to_string);
        let allowed = origin.as_deref().filter(|o| http.allowed_origins.contains(*o));
        let refusal = http.check_access(&request, origin.as_deref(), allowed);
        let answer = http.answer(&mut request, refusal, allowed);
        let mut sent = Vec::new();
        answer
            .raw_print(&mut sent, HTTPVersion(1, 1), &[], false, None)
            .unwrap();
        String::from_utf8(sent).unwrap()
    }

    #[test]
    fn untrusted_origins_and_plain_forms_cannot_issue_capabilities() {
        let http = http();
        for (origin, custom_header) in [
            (Some("null"), true),
            (Some("https://evil.example"), true),
            (None, false),
        ] {
            let mut request = TestRequest::new()
                .with_path("/api/preview-capability")
                .with_method(Method::Post)
                .with_body(r#"{"target":"/view/0/work/a.html"}"#)
                .with_header(Header::from_bytes("Host", HOST).unwrap());
            if let Some(origin) = origin {
                request = request.with_header(Header::from_bytes("Origin", origin).unwrap());
            }
            if custom_header {
                request = request.with_header(Header::from_bytes("X-Overlord", "1").unwrap());
            }
            let mut request: Request = request.into();
            let origin = header(&request, "Origin").map(str::to_string);
            let allowed = origin.as_deref().filter(|o| http.allowed_origins.contains(*o));
            let refusal = http.check_access(&request, origin.as_deref(), allowed);
            let response = http.answer(&mut request, refusal, allowed);
            assert_eq!(response.status_code().0, 403);
        }
    }

    #[test]
    fn keys_are_random_and_unkeyed_navigations_never_issue_one() {
        let one = new_view_key();
        assert_eq!(one.len(), 32);
        assert_ne!(one, new_view_key());
        let http = http();
        for headers in [&[][..], &[NAVIGATE][..], &[NULL, NAVIGATE][..]] {
            let answer = get(&http, "/view/0/work/index.html", headers);
            assert!(
                answer.starts_with("HTTP/1.1 404 ") || answer.starts_with("HTTP/1.1 403 "),
                "{answer}"
            );
            assert!(!answer.contains("Location:"), "{answer}");
        }
    }

    #[test]
    fn a_stale_key_is_not_renewed_even_by_navigation() {
        let http = http();
        let path = "/view/ffffffffffffffffffffffffffffffff/0/work/index.html";
        for headers in [&[NULL][..], &[NAVIGATE][..], &[NULL, NAVIGATE][..]] {
            let response = get(&http, path, headers);
            assert!(
                response.starts_with("HTTP/1.1 403 ") || response.starts_with("HTTP/1.1 404 "),
                "{response}"
            );
            assert!(!response.contains("Location:"), "{response}");
        }
    }

    #[test]
    fn extension_credentials_cannot_be_used_to_access_files() {
        let http = http();
        http.preview_caps.insert_ext("ext-key", "csv-view");
        assert_eq!(
            http.sandboxed("/view/ext-key/0/work/file.txt"),
            super::super::preview_caps::Sandboxed::Refused
        );
    }

    #[test]
    fn theme_requires_an_extension_capability() {
        let http = http();
        http.preview_caps.insert_ext("ext-key", "csv-view");
        let protected = get(&http, "/ext/ext-key/theme.css", &[NULL]);
        assert!(protected.starts_with("HTTP/1.1 200 "), "{protected}");
        for path in ["/ext/theme.css", "/ext/stale/theme.css"] {
            let refused = get(&http, path, &[NULL]);
            assert!(refused.starts_with("HTTP/1.1 403 "), "{refused}");
        }
        http.preview_caps.expire("ext-key");
        assert!(get(&http, "/ext/ext-key/theme.css", &[NULL]).starts_with("HTTP/1.1 403 "));
    }

    fn fixture() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("overlord-preview-cap-{}", std::process::id()));
        let allowed = root.join("allowed");
        let outside = root.join("outside");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(allowed.join("asset.js"), b"ok").unwrap();
        std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), allowed.join("link.txt")).unwrap();
        std::fs::canonicalize(root).unwrap()
    }

    fn check_request_boundary(http: &Http, own: &str) {
        let own_with_query = format!("{own}?version=1");
        assert!(matches!(
            http.sandboxed(&own_with_query),
            super::super::preview_caps::Sandboxed::View(_, _)
        ));
        let foreign = get(http, own, &[("Origin", "https://evil.example")]);
        assert!(foreign.starts_with("HTTP/1.1 403 "), "{foreign}");
        let sandbox = get(http, own, &[NULL]);
        assert!(!sandbox.starts_with("HTTP/1.1 403 "), "{sandbox}");
        assert!(sandbox.contains("Access-Control-Allow-Origin: *"), "{sandbox}");
        assert!(sandbox.contains("Referrer-Policy: no-referrer"), "{sandbox}");
        http.preview_caps.expire("test-key");
        assert_eq!(http.sandboxed(own), super::super::preview_caps::Sandboxed::Refused);
    }

    fn preview_path(pane: &str, file: &std::path::Path) -> String {
        format!(
            "/view/test-key/{pane}/{}",
            file.display().to_string().trim_start_matches('/')
        )
    }

    #[test]
    fn leaked_capability_is_confined_to_one_pane_and_directory() {
        let root = fixture();
        let allowed = root.join("allowed");
        let outside = root.join("outside");
        let http = http();
        http.preview_caps.insert_view("test-key", "%0", allowed.clone());
        let own = preview_path("0", &allowed.join("asset.js"));
        assert!(matches!(
            http.sandboxed(&own),
            super::super::preview_caps::Sandboxed::View(_, _)
        ));
        for denied in [
            preview_path("1", &allowed.join("asset.js")),
            preview_path("0", &outside.join("secret.txt")),
            "/ext/test-key/csv/index.html".to_string(),
        ] {
            assert_eq!(
                http.sandboxed(&denied),
                super::super::preview_caps::Sandboxed::Refused,
                "{denied}"
            );
        }
        assert!(
            http.preview_caps
                .open_view("test-key", "%0", &allowed.join("link.txt"))
                .is_none()
        );
        check_request_boundary(&http, &own);
        let _ = std::fs::remove_dir_all(root);
    }
}
