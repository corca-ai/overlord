//! Requests go through the daemon's whole router, without a socket in between.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, TestRequest};

use super::super::routes::prepare_live;
use super::super::{Config, Http};
use crate::tmux::fake;

const PEER: &str = "https://mac.tail.ts.net:7377";

pub(super) const TRUSTED: [(&str, &str); 2] = [("Host", "localhost:7377"), ("X-Overlord", "1")];

pub(super) struct Daemon(pub(super) Http);

pub(super) struct Answer {
    pub(super) status: u16,
    headers: Vec<Header>,
    body: Vec<u8>,
}

impl Answer {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        let found = self
            .headers
            .iter()
            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name));
        found.map(|h| h.value.as_str())
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub(super) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    fn error(&self) -> (u16, String) {
        (self.status, self.json()["error"].as_str().unwrap_or_default().into())
    }
}

pub(super) fn request(method: Method, path: &str, headers: &[(&str, &str)], body: &'static str) -> Request {
    // Not a loopback address: who owns the other end of one is looked up on Linux.
    let mut test = TestRequest::new()
        .with_method(method)
        .with_path(path)
        .with_remote_addr("100.64.0.9:4000".parse().unwrap())
        .with_body(body);
    for (name, value) in headers {
        test = test.with_header(Header::from_bytes(*name, *value).unwrap());
    }
    test.into()
}

impl Daemon {
    pub(super) fn new() -> Self {
        Self::called("mac", "127.0.0.1:7377", vec![("mac".into(), PEER.into())], &[])
    }

    /// One of several hosts, some of which cannot dial.
    pub(super) fn called(name: &str, listen: &str, peers: Vec<(String, String)>, one_way: &[&str]) -> Self {
        fake::install(fake::Backend::Model(Box::new(fake::Fake::new())));
        let cfg = Config {
            listen: listen.into(),
            name: name.into(),
            peers,
            one_way: one_way.iter().map(|host| host.to_string()).collect(),
        };
        Self(Http::new(
            cfg,
            Arc::default(),
            Arc::new(Mutex::new(json!({"accounts": [], "updated_at": 0}))),
        ))
    }

    pub(super) fn handle(&self, req: Request) {
        self.0.handle(req);
    }

    pub(super) fn ask(&self, mut req: Request) -> Answer {
        let (origin, refusal) = self.0.admit(&req);
        let resp = self.0.answer(&mut req, origin.as_deref(), refusal);
        Answer {
            status: resp.status_code().0,
            headers: resp.headers().to_vec(),
            body: resp.into_reader().into_inner(),
        }
    }

    pub(super) fn get(&self, path: &str) -> Answer {
        self.get_with(path, &[])
    }

    pub(super) fn get_with(&self, path: &str, headers: &[(&str, &str)]) -> Answer {
        let headers = [&[("Host", "localhost:7377")], headers].concat();
        self.ask(request(Method::Get, path, &headers, ""))
    }

    pub(super) fn post(&self, path: &str, body: &Value) -> Answer {
        self.post_text(path, body.to_string())
    }

    fn post_text(&self, path: &str, body: String) -> Answer {
        self.ask(request(Method::Post, path, &TRUSTED, body.leak()))
    }

    fn keys(&self, body: Value) -> (u16, String) {
        self.post("/api/keys", &body).error()
    }
}

/// What reached tmux as input, in order.
fn typed() -> Vec<String> {
    let sent = |line: &&String| {
        ["send-keys", "paste-buffer", "load-buffer"]
            .iter()
            .any(|c| line.starts_with(c))
    };
    let short = |line: &String| match line.split_once("overlord-") {
        Some((command, rest)) => format!("{command}BUF {}", rest.split_once(' ').unwrap().1),
        None => line.clone(),
    };
    fake::with(|t| t.log.iter().filter(sent).map(short).collect())
}

/// A pane whose program runs in `dir`.
pub(super) struct Shell(Child);

impl Shell {
    pub(super) fn in_dir(dir: &Path) -> Self {
        let child = Command::new("sleep").arg("60").current_dir(dir).spawn().unwrap();
        fake::with(|t| t.pane_pid = child.id());
        Self(child)
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn only_known_hosts_and_origins_are_answered() {
    let daemon = Daemon::new();
    let sessions = |headers: &[(&str, &str)]| daemon.ask(request(Method::Get, "/api/sessions", headers, ""));
    let own = ("Host", "localhost:7377");
    assert_eq!(sessions(&[]).error(), (421, "host not allowed".into()));
    // A name that a hostile DNS server points at this machine.
    assert_eq!(
        sessions(&[("Host", "evil.example:7377")]).error(),
        (421, "host not allowed".into())
    );
    let foreign = [own, ("Origin", "https://evil.example")];
    assert_eq!(sessions(&foreign).error(), (403, "origin not allowed".into()));
    let image = [own, ("Sec-Fetch-Site", "cross-site")];
    assert_eq!(sessions(&image).error(), (403, "cross-site request".into()));
    assert_eq!(sessions(&[own, ("Sec-Fetch-Site", "same-origin")]).status, 200);
    let peer = sessions(&[
        ("Host", "mac.tail.ts.net:7377"),
        ("Origin", PEER),
        ("Sec-Fetch-Site", "cross-site"),
    ]);
    assert_eq!(
        (peer.status, peer.header("Access-Control-Allow-Origin")),
        (200, Some(PEER))
    );
}

#[test]
fn a_sandboxed_page_reaches_its_files_and_nothing_else() {
    let daemon = Daemon::new();
    let sandboxed = |path: &str| daemon.get_with(path, &[("Origin", "null")]);
    assert_eq!(sandboxed("/api/sessions").status, 403);
    let theme = sandboxed("/ext/theme.css");
    assert_eq!(
        (theme.status, theme.header("Access-Control-Allow-Origin")),
        (200, Some("*"))
    );
    assert_eq!(
        sandboxed("/view/guess/0/etc/hosts").error(),
        (403, "invalid view token".into())
    );
}

#[test]
fn a_change_needs_the_header_that_forces_a_preflight() {
    let daemon = Daemon::new();
    let own = ("Host", "localhost:7377");
    let bare = daemon.ask(request(Method::Post, "/api/keys", &[own], "{}"));
    assert_eq!(bare.error(), (403, "missing x-overlord header".into()));
    assert_eq!(
        daemon.post_text("/api/seen", "{".into()).error(),
        (400, "bad json".into())
    );
    assert_eq!(
        daemon.post_text("/api/seen", " ".repeat(1025)).error(),
        (400, "bad body".into())
    );
    let preflight = daemon.ask(request(Method::Options, "/api/keys", &[own, ("Origin", PEER)], ""));
    let allowed = preflight.header("Access-Control-Allow-Headers").unwrap();
    assert!(preflight.status == 204 && allowed.contains("x-overlord"));
}

#[test]
fn unknown_paths_and_methods_are_not_found() {
    let daemon = Daemon::new();
    assert_eq!(daemon.get("/api/nothing").status, 404);
    assert_eq!(daemon.post("/api/nothing", &json!({})).status, 404);
    let put = request(Method::Put, "/api/keys", &[("Host", "localhost:7377")], "");
    assert_eq!(daemon.ask(put).status, 404);
}

#[test]
fn answers_are_neither_framed_nor_kept_and_text_is_packed_on_request() {
    let daemon = Daemon::new();
    let plain = daemon.get("/sw.js");
    assert_eq!(plain.header("X-Frame-Options"), Some("DENY"));
    assert_eq!(daemon.get("/api/peers").header("Cache-Control"), Some("no-store"));
    let packed = daemon.get_with("/sw.js", &[("Accept-Encoding", "gzip")]);
    assert_eq!(packed.header("Content-Encoding"), Some("gzip"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(&packed.body[..])
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, plain.text());
    let vendored = daemon.get(super::super::assets::GHOSTTY_EXT);
    assert!(vendored.header("Cache-Control").unwrap().contains("immutable"));
}

#[test]
fn the_terminal_engine_is_named_so_that_it_compiles_while_it_arrives() {
    let daemon = Daemon::new();
    let code = daemon.get(super::super::assets::GHOSTTY_WASM);
    assert_eq!(code.header("Content-Type"), Some("application/wasm"));
    assert!(code.header("Cache-Control").unwrap().contains("immutable"));
    let mut head = [0; 4];
    flate2::read::GzDecoder::new(&code.body[..])
        .read_exact(&mut head)
        .unwrap();
    assert_eq!(&head, b"\0asm");
}

#[test]
fn sessions_are_listed_once_per_change() {
    let daemon = Daemon::new();
    let first = daemon.get("/api/sessions?watcher=1");
    let listed = first.json();
    assert_eq!(
        (listed["host"].as_str(), listed["sessions"][0]["pane"].as_str()),
        (Some("mac"), Some("%0"))
    );
    assert_eq!(listed["sessions"][0]["agent"], "shell");
    let tag = first.header("ETag").unwrap();
    let again = daemon.get_with("/api/sessions?watcher=1", &[("If-None-Match", tag)]);
    assert_eq!((again.status, again.body.len()), (304, 0));
    let peers = daemon.get("/api/peers").json();
    assert_eq!(peers, json!({"self": "mac", "peers": [{"name": "mac", "url": PEER}]}));
}

#[test]
fn a_dashboard_whose_stream_is_gone_is_told_so() {
    let daemon = Daemon::new();
    let keep = |more: &str| daemon.get(&format!("/api/sessions/keep?viewer={}{more}", "a".repeat(32)));
    assert_eq!(keep("").error(), (410, "stream ended".into()));
    assert_eq!(keep("&close=1").status, 200);
}

#[test]
fn a_screen_is_read_from_a_pane_that_exists() {
    let daemon = Daemon::new();
    assert_eq!(daemon.get("/api/screen").error(), (400, "pane required".into()));
    for unknown in ["%259", "0", "%250;kill-server"] {
        assert_eq!(
            daemon.get(&format!("/api/screen?pane={unknown}")).error(),
            (404, "unknown pane".into())
        );
    }
    let screen = daemon.get("/api/screen?pane=%250&ansi=1").json();
    assert_eq!(
        (screen["width"].as_u64(), screen["height"].as_u64()),
        (Some(120), Some(40))
    );
    assert_eq!(fake::with(|t| t.ran("capture-pane -p -e -N -S 0 -E 39 -t %0")), 1);
}

#[test]
fn typed_text_and_keys_reach_the_pane() {
    let daemon = Daemon::new();
    assert_eq!(
        daemon.keys(json!({"pane": "%0", "text": "hello", "submit": true})).0,
        200
    );
    assert_eq!(daemon.keys(json!({"pane": "%0", "text": "é", "raw": true})).0, 200);
    assert_eq!(daemon.keys(json!({"pane": "%0", "key": "S-Up"})).0, 200);
    assert_eq!(
        typed(),
        [
            "load-buffer -b BUF hello",
            "paste-buffer -p -d -b BUF -t %0",
            "send-keys -t %0 Enter",
            "send-keys -H -t %0 c3 a9",
            "send-keys -t %0 S-Up",
        ]
    );
    // More than fits in one tmux command.
    daemon.keys(json!({"pane": "%0", "text": "가".repeat(400), "raw": true}));
    let parts = typed().split_off(5);
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|p| p.ends_with("ea b0 80")), "whole letters");
}

#[test]
fn a_pasted_image_becomes_a_file_of_this_host() {
    let daemon = Daemon::new();
    let saved = daemon.post_text("/api/image", "GIF89a...".into()).json();
    let path = saved["path"].as_str().unwrap();
    assert!(path.ends_with(".gif"), "{path}");
    assert_eq!(std::fs::read(path).unwrap(), b"GIF89a...");
    assert_eq!(
        daemon.post_text("/api/image", "#!/bin/sh".into()).error(),
        (415, "not a PNG, JPEG, GIF, or WebP image".into())
    );
    let bare = request(Method::Post, "/api/image", &[("Host", "localhost:7377")], "GIF89a");
    assert_eq!(daemon.ask(bare).status, 403);
}

#[test]
fn a_repeated_request_types_once() {
    let daemon = Daemon::new();
    for _ in 0..2 {
        assert_eq!(daemon.keys(json!({"pane": "%0", "key": "Enter", "id": "one"})).0, 200);
    }
    assert_eq!(daemon.keys(json!({"pane": "%0", "key": "Enter", "id": "two"})).0, 200);
    assert_eq!(typed().len(), 2);
    // One that failed was not typed: its retry must be.
    fake::with(|t| t.refuse = Some("send-keys"));
    assert_eq!(
        daemon.keys(json!({"pane": "%0", "key": "Up", "id": "three"})),
        (400, "refused".into())
    );
    fake::with(|t| t.refuse = None);
    assert_eq!(daemon.keys(json!({"pane": "%0", "key": "Up", "id": "three"})).0, 200);
    assert_eq!(typed().last().unwrap(), "send-keys -t %0 Up");
}

#[test]
fn every_control_key_of_a_keyboard_is_passed_on() {
    let daemon = Daemon::new();
    let keys = ["C-]", "C-\\", "C-^", "C-Space"];
    for key in keys {
        assert_eq!(daemon.keys(json!({"pane": "%0", "key": key})).0, 200, "{key}");
    }
    assert_eq!(typed(), keys.map(|key| format!("send-keys -t %0 {key}")));
}

#[test]
fn a_long_paste_is_taken_whole() {
    let daemon = Daemon::new();
    let long = "한글\n".repeat(140_000);
    assert_eq!(daemon.keys(json!({"pane": "%0", "text": long})).0, 200);
}

#[test]
fn input_that_is_not_allowed_never_reaches_tmux() {
    let daemon = Daemon::new();
    let long = "x".repeat(16 * 1024 + 1);
    let huge = "x".repeat(1024 * 1024 + 1);
    for (body, refusal) in [
        (json!({"pane": "%9", "key": "Enter"}), (404, "unknown pane")),
        (json!({"pane": "%0", "key": "F12"}), (400, "key not allowed")),
        (json!({"pane": "%0", "text": long, "raw": true}), (400, "text too long")),
        (json!({"pane": "%0", "text": huge}), (400, "text too long")),
        // For an agent, and the pane is a shell: it would run what it is sent.
        (
            json!({"pane": "%0", "text": "rm", "expect_idle": true}),
            (409, "pane does not run an agent"),
        ),
        (
            json!({"pane": "%0", "text": "rm", "expect_session_id": "a"}),
            (409, "pane does not run the expected session"),
        ),
    ] {
        assert_eq!(daemon.keys(body), (refusal.0, refusal.1.into()));
    }
    fake::with(|t| t.mode = "copy-mode");
    let refused = daemon.keys(json!({"pane": "%0", "text": "hi", "expect_idle": true}));
    assert_eq!(refused, (409, "pane is in a tmux mode".into()));
    assert_eq!(typed(), Vec::<String>::new());
}

#[test]
fn what_is_meant_for_an_agent_waits_until_tmux_tells_that_it_is_there() {
    let daemon = Daemon::new();
    daemon.get("/api/sessions");
    fake::with(|t| t.silent = Some("list-panes"));
    let refused = daemon.keys(json!({"pane": "%0", "text": "hi", "expect_idle": true}));
    assert_eq!(refused, (409, "tmux did not answer".into()));
    assert_eq!(typed(), Vec::<String>::new());
}

#[test]
fn the_prefix_key_takes_a_tmux_command() {
    let daemon = Daemon::new();
    daemon.keys(json!({"pane": "%0", "key": "C-b"}));
    assert_eq!(typed(), Vec::<String>::new(), "the prefix alone waits");
    daemon.keys(json!({"pane": "%0", "text": "%"}));
    assert_eq!(fake::with(|t| t.ran("split-window -h -t %0")), 1);
    // Twice is the key itself, and a key tmux does not know goes through behind it.
    daemon.keys(json!({"pane": "%0", "key": "C-b"}));
    daemon.keys(json!({"pane": "%0", "key": "C-b"}));
    daemon.keys(json!({"pane": "%0", "text": "\u{2}", "raw": true}));
    daemon.keys(json!({"pane": "%0", "text": "q", "raw": true}));
    assert_eq!(
        typed(),
        ["send-keys -t %0 C-b", "send-keys -t %0 C-b", "send-keys -H -t %0 71"]
    );
}

#[test]
fn text_typed_right_behind_a_tmux_command_goes_to_the_terminal() {
    let daemon = Daemon::new();
    daemon.keys(json!({"pane": "%0", "key": "C-b"}));
    daemon.keys(json!({"pane": "%0", "text": "%l", "raw": true}));
    assert_eq!(fake::with(|t| t.ran("split-window -h -t %0")), 1);
    // The prefix too may arrive in the midst of what was typed.
    daemon.keys(json!({"pane": "%0", "text": "a\u{2}%b\u{2}", "raw": true}));
    daemon.keys(json!({"pane": "%0", "text": "%", "raw": true}));
    assert_eq!(fake::with(|t| t.ran("split-window -h -t %0")), 3);
    assert_eq!(
        typed(),
        [
            "send-keys -H -t %0 6c",
            "send-keys -H -t %0 61",
            "send-keys -H -t %0 62"
        ]
    );
}

#[test]
fn a_key_tmux_left_unanswered_is_not_pressed_twice() {
    let daemon = Daemon::new();
    let enter = json!({"pane": "%0", "key": "Enter", "id": "a-1"});
    fake::with(|t| t.silent = Some("send-keys"));
    assert_eq!(daemon.keys(enter.clone()), (400, "tmux did not answer".into()));
    fake::with(|t| t.silent = None);
    daemon.keys(enter);
    assert_eq!(typed(), ["send-keys -t %0 Enter"]);
}

#[test]
fn a_key_for_a_pane_tmux_does_not_tell_of_may_be_sent_again() {
    let daemon = Daemon::new();
    let key = json!({"pane": "%0", "key": "Enter", "id": "a-1"});
    fake::with(|t| t.silent = Some("list-panes"));
    assert_eq!(daemon.keys(key.clone()), (503, "tmux did not answer".into()));
    fake::with(|t| t.silent = None);
    daemon.keys(key);
    assert_eq!(typed(), ["send-keys -t %0 Enter"]);
}

#[test]
fn terminals_stay_in_the_list_while_tmux_does_not_answer() {
    let daemon = Daemon::new();
    let listed = || daemon.get("/api/sessions").json()["sessions"].as_array().unwrap().len();
    assert_eq!(listed(), 1);
    fake::with(|t| t.silent = Some("list-panes"));
    std::thread::sleep(Duration::from_millis(850));
    assert_eq!(listed(), 1);
}

#[test]
fn seen_names_a_pane_of_this_host() {
    let daemon = Daemon::new();
    assert_eq!(
        daemon.post("/api/seen", &json!({"pane": "0"})).error(),
        (400, "invalid pane".into())
    );
    assert_eq!(
        daemon.post("/api/seen", &json!({"pane": "%9"})).error(),
        (404, "unknown pane".into())
    );
    assert_eq!(
        daemon.post("/api/seen", &json!({"pane": "%0"})).json(),
        json!({"ok": true})
    );
}

#[test]
fn terminals_are_created_and_moved_through_the_api() {
    let daemon = Daemon::new();
    let create = json!({"request_id": "http-test-0001", "kind": "pane", "target": "%0", "cwd": "/"});
    assert_eq!(
        daemon.post("/api/terminal-create", &create).json(),
        json!({"pane": "%1"})
    );
    assert_eq!(
        daemon.get("/api/sessions").json()["sessions"].as_array().unwrap().len(),
        2
    );
    let refuse = |source: &str, target: &str, mode: &str| {
        daemon
            .post(
                "/api/pane-move",
                &json!({"source": source, "target": target, "mode": mode}),
            )
            .error()
    };
    assert_eq!(refuse("%0", "%0", "swap"), (400, "invalid panes".into()));
    assert_eq!(refuse("%0", "1", "swap"), (400, "invalid panes".into()));
    assert_eq!(refuse("%0", "%9", "swap"), (404, "unknown pane".into()));
    assert_eq!(refuse("%0", "%1", "explode"), (400, "invalid move mode".into()));
    assert_eq!(
        refuse("%0", "%1", "join"),
        (409, "pane is already in that window".into())
    );
    let swap = json!({"source": "%0", "target": "%1", "mode": "swap"});
    assert_eq!(daemon.post("/api/pane-move", &swap).status, 200);
    let gone = daemon.post("/api/viewport", &json!({"viewer": "x", "cols": 50, "rows": 30}));
    assert_eq!(gone.error(), (409, "viewer expired".into()));
}

#[test]
fn a_live_stream_needs_a_pane_that_exists() {
    let _daemon = Daemon::new();
    let refusal = |url: &str| prepare_live(url).map(|_| ()).unwrap_err().status_code().0;
    assert_eq!((refusal("/api/live"), refusal("/api/live?pane=%259")), (400, 404));
    let (target, _slot) = prepare_live("/api/live?pane=%250").unwrap_or_else(|_| unreachable!("a live pane"));
    assert!(target.alive() && target.pane == "%0" && target.session == "$0");
}

#[test]
fn shared_quotas_and_settings_are_checked_and_kept() {
    let daemon = Daemon::new();
    assert_eq!(
        daemon.post("/api/quota-cache", &json!({"accounts": 1})).error(),
        (400, "bad accounts".into())
    );
    assert_eq!(daemon.post("/api/quota-cache", &json!({"accounts": []})).status, 200);
    assert!(daemon.get("/api/quotas").json()["accounts"].is_array());
    let saved = daemon
        .post(
            "/api/settings",
            &json!({"term_font_size": 500, "updated_at": crate::now_ms()}),
        )
        .json();
    let size = saved["term_font_size"].as_u64().unwrap();
    assert!(size > 12 && size < 500, "kept within what a screen can show: {size}");
    assert_eq!(daemon.get("/api/settings").json()["term_font_size"], size);
}
