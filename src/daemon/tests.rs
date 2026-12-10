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

mod preview_address {
    use super::super::routes::{Sandboxed, sandboxed};

    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn fetch(url: &str) -> Sandboxed<'_> {
        sandboxed(url, KEY, false)
    }

    fn navigate(url: &str) -> Sandboxed<'_> {
        sandboxed(url, KEY, true)
    }

    /// The preview and its own files: every relative link keeps the key.
    #[test]
    fn is_served_with_the_key() {
        let page = format!("/view/{KEY}/0/work/index.html");
        assert_eq!(fetch(&page), Sandboxed::View("0/work/index.html"));
        assert_eq!(navigate(&page), Sandboxed::View("0/work/index.html"));
        let script = format!("/view/{KEY}/0/work/app.js?v=2");
        assert_eq!(fetch(&script), Sandboxed::View("0/work/app.js"));
        let asset = format!("/ext/{KEY}/csv-view/dist/main.js");
        assert_eq!(fetch(&asset), Sandboxed::Ext("csv-view/dist/main.js"));
        assert_eq!(fetch("/ext/theme.css"), Sandboxed::Theme);
    }

    /// A page that was not given the address cannot fetch a file by writing the rest of it.
    #[test]
    fn is_refused_to_a_fetch_without_the_key() {
        for guess in [
            "/view/0/work/secret.txt",
            "/view/%250/work/secret.txt",
            "/view/0123456789abcdef0123456789abcdee/0/work/secret.txt",
            "/view/0123456789ABCDEF0123456789ABCDEF/0/work/secret.txt",
            "/view/0123456789abcdef0123456789abcdef",
            "/view//0/work/secret.txt",
            "/ext/csv-view/index.html",
            "/ext/csv-view/extension.json",
            "/ext/theme.css/x",
            "/view/",
            "/api/file",
        ] {
            assert_eq!(fetch(guess), Sandboxed::Refused, "{guess}");
        }
    }

    /// The dashboard opens a preview by navigating a frame or a tab, which is sent on.
    #[test]
    fn is_where_a_navigation_without_the_key_is_sent() {
        let to = |address: String| Sandboxed::Redirect(address);
        let page = format!("/view/{KEY}/0/work/index.html");
        assert_eq!(navigate("/view/0/work/index.html"), to(page.clone()));
        let entry = format!("/ext/{KEY}/csv-view/index.html");
        assert_eq!(navigate("/ext/csv-view/index.html"), to(entry));
        // A key from before a restart is replaced, not kept as the pane.
        let old = "/view/ffffffffffffffffffffffffffffffff/0/work/index.html";
        assert_eq!(navigate(old), to(page));
        assert_eq!(navigate("/api/file"), Sandboxed::Refused);
    }

    #[test]
    fn keeps_the_query_and_an_extension_id_shaped_like_a_key() {
        let to = |address: String| Sandboxed::Redirect(address);
        let page = format!("/view/{KEY}/0/work/index.html?tab=2");
        assert_eq!(navigate("/view/0/work/index.html?tab=2"), to(page.clone()));
        let old = "/view/ffffffffffffffffffffffffffffffff/0/work/index.html?tab=2";
        assert_eq!(navigate(old), to(page));
        let id = "ffffffffffffffffffffffffffffffff";
        let entry = format!("/ext/{KEY}/{id}/index.html");
        assert_eq!(navigate(&format!("/ext/{id}/index.html")), to(entry));
    }
    /// Only a segment shaped like a key is taken for an old one.
    #[test]
    fn keeps_a_first_segment_that_is_no_key() {
        for kept in ["f".repeat(33), "z".repeat(32), format!("0{}", "z".repeat(31))] {
            let sent = Sandboxed::Redirect(format!("/view/{KEY}/{kept}/0/index.html"));
            assert_eq!(navigate(&format!("/view/{kept}/0/index.html")), sent);
        }
    }
}

/// The same rule where requests arrive: the origin check, the route and the headers.
mod preview_requests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};

    use tiny_http::{HTTPVersion, Header, Request, TestRequest};

    use super::super::http_util::header;
    use super::super::routes::new_view_key;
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
            view_key: new_view_key(),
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
    fn a_key_is_128_random_bits_in_hex() {
        let (one, other) = (new_view_key(), new_view_key());
        for key in [&one, &other] {
            assert_eq!(key.len(), 32);
            assert!(key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{key}");
        }
        assert_ne!(one, other);
    }

    #[test]
    fn a_fetch_without_the_key_is_refused() {
        let http = http();
        let file = "/view/0/work/secret.txt";
        for path in [file, "/ext/csv-view/index.html"] {
            let from_sandbox = get(&http, path, &[NULL]);
            assert!(from_sandbox.starts_with("HTTP/1.1 403 "), "{from_sandbox}");
            assert!(from_sandbox.contains("origin not allowed"), "{from_sandbox}");
        }
        // No origin at all: a script, style or image element, or a client that says nothing.
        for mode in [None, Some("no-cors"), Some("cors"), Some("same-origin")] {
            let headers: Vec<_> = mode.iter().map(|mode| ("Sec-Fetch-Mode", *mode)).collect();
            let answer = get(&http, file, &headers);
            assert!(answer.starts_with("HTTP/1.1 404 "), "{mode:?}: {answer}");
            assert!(answer.ends_with(r#"{"error":"not found"}"#), "{mode:?}: {answer}");
        }
        // Even a navigation is not answered to a sandboxed frame that names its origin.
        assert!(get(&http, file, &[NULL, NAVIGATE]).starts_with("HTTP/1.1 403 "));
    }

    #[test]
    fn a_navigation_without_the_key_is_redirected_to_the_keyed_address() {
        let http = http();
        let answer = get(&http, "/view/0/work/index.html?tab=2", &[NAVIGATE]);
        assert!(answer.starts_with("HTTP/1.1 302 "), "{answer}");
        let location = format!("\r\nLocation: /view/{}/0/work/index.html?tab=2\r\n", http.view_key);
        assert!(answer.contains(&location), "{answer}");
        assert!(answer.contains("\r\nReferrer-Policy: no-referrer\r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\n"), "no body: {answer}");
    }

    #[test]
    fn a_fetch_with_the_key_reaches_the_preview() {
        let http = http();
        // Neither names a pane or an installed extension, so nothing outside the test is read.
        let view = get(&http, &format!("/view/{}/malformed", http.view_key), &[NULL]);
        assert!(view.starts_with("HTTP/1.1 400 "), "{view}");
        assert!(view.contains("invalid view path"), "{view}");
        let asset = get(&http, &format!("/ext/{}/NOT_AN_ID/main.js", http.view_key), &[NULL]);
        assert!(asset.contains("extension asset not found"), "{asset}");
        let theme = get(&http, "/ext/theme.css", &[NULL]);
        assert!(theme.starts_with("HTTP/1.1 200 "), "{theme}");
        for answer in [&view, &asset, &theme] {
            assert!(answer.contains("\r\nAccess-Control-Allow-Origin: *\r\n"), "{answer}");
            assert!(answer.contains("\r\nReferrer-Policy: no-referrer\r\n"), "{answer}");
        }
    }

    #[test]
    fn the_key_admits_no_other_site_and_scopes_an_extension() {
        let http = http();
        let keyed = format!("/view/{}/malformed", http.view_key);
        let foreign = get(&http, &keyed, &[("Origin", "https://other.example")]);
        assert!(foreign.starts_with("HTTP/1.1 403 "), "{foreign}");
        let own = format!("http://{HOST}/ext/{}/csv-view/", http.view_key);
        let policy = http.ext_csp("csv-view");
        assert!(
            policy.contains(&format!("script-src 'unsafe-inline' {own};")),
            "{policy}"
        );
        assert!(!policy.contains(&format!("http://{HOST}/ext/csv-view/")), "{policy}");
    }
}
