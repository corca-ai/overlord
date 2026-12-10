//! The rules where requests arrive: the origin check, the route and the headers.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use tiny_http::{HTTPVersion, Header, Request, TestRequest};

use super::super::http_util::{board_origin, header};
use super::super::scan::ScanCache;
use super::super::seen::IdleSettle;
use super::super::{Config, Http, peer};

const HOST: &str = "127.0.0.1:7377";
const BOARD: &str = "https://board.example/agent-company/";
const BOARD_ORIGIN: (&str, &str) = ("Origin", "https://board.example");
const REGULAR: &str = "/vendor/inconsolata-3.5.1/Regular.woff2";
const BOLD: &str = "/vendor/inconsolata-3.5.1/Bold.woff2";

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
        allowed_hosts: HashSet::from([HOST.to_string()]),
        allowed_origins: HashSet::from([format!("http://{HOST}")]),
        board_origin: None,
        access: peer::Access::from_env(HOST),
    }
}

fn with_board() -> Http {
    Http {
        board_origin: board_origin(BOARD),
        ..http()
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
    // A font body is not text; equal bytes still compare equal once lossily decoded.
    String::from_utf8_lossy(&sent).into_owned()
}

/// The font files exist only in a real build; a placeholder `web/dist` has none to serve.
fn font_is_built() -> bool {
    super::super::assets::serve_web_asset(REGULAR).is_some()
}

#[test]
fn a_board_origin_is_spelled_as_a_browser_sends_it() {
    for (board, origin) in [
        (BOARD, "https://board.example"),
        ("http://127.0.0.1:8080/agent-company/", "http://127.0.0.1:8080"),
        ("https://Board.Example:443/", "https://board.example"),
        ("http://board.example:80/", "http://board.example"),
        ("https://board.example:8443", "https://board.example:8443"),
    ] {
        assert_eq!(board_origin(board).as_deref(), Some(origin), "{board}");
    }
    assert_eq!(board_origin("board.example"), None);
}

#[test]
fn the_board_reads_the_fonts_and_only_the_fonts() {
    let http = with_board();
    for path in [REGULAR, BOLD] {
        let answer = get(&http, path, &[BOARD_ORIGIN]);
        assert!(!answer.contains("origin not allowed"), "{path}: {answer}");
        assert!(answer.contains("\r\nVary: Origin\r\n"), "{path}: {answer}");
        if font_is_built() {
            assert!(answer.starts_with("HTTP/1.1 200 "), "{path}: {answer}");
            assert!(
                answer.contains("\r\nAccess-Control-Allow-Origin: https://board.example\r\n"),
                "{answer}"
            );
            assert!(!answer.contains("Access-Control-Allow-Origin: *"), "{answer}");
            assert!(!answer.contains("Access-Control-Allow-Methods"), "{answer}");
        }
    }
}

#[test]
fn no_other_origin_or_path_is_opened_to_the_board() {
    let http = with_board();
    for (path, origin) in [
        (REGULAR, "https://other.example"),
        (REGULAR, "https://board.example:8443"),
        (REGULAR, "http://board.example"),
        (REGULAR, "https://board.example.evil.example"),
        (REGULAR, "null"),
        ("/vendor/inconsolata-3.5.1/OFL.txt", "https://board.example"),
        ("/assets/Regular-abc.woff2", "https://board.example"),
        ("/api/sessions", "https://board.example"),
        ("/", "https://board.example"),
    ] {
        let answer = get(&http, path, &[("Origin", origin)]);
        assert!(answer.starts_with("HTTP/1.1 403 "), "{path} from {origin}: {answer}");
        assert!(answer.contains("origin not allowed"), "{path} from {origin}: {answer}");
        assert!(
            !answer.contains("Access-Control-Allow-Origin"),
            "{path} from {origin}: {answer}"
        );
    }
    let without = get(&http, REGULAR, &[]);
    assert!(!without.contains("Access-Control-Allow-Origin"), "{without}");
    assert!(without.contains("\r\nVary: Origin\r\n"), "{without}");
}

#[test]
fn without_a_board_no_site_reads_the_fonts() {
    let http = http();
    let answer = get(&http, REGULAR, &[BOARD_ORIGIN]);
    assert!(answer.starts_with("HTTP/1.1 403 "), "{answer}");
    assert!(answer.contains("origin not allowed"), "{answer}");
}

#[test]
fn a_font_alias_serves_the_bytes_of_the_bundled_file() {
    if !font_is_built() {
        return;
    }
    let http = http();
    let body = |answer: &str| answer.split_once("\r\n\r\n").map(|(_, body)| body.to_string());
    let alias = get(&http, REGULAR, &[]);
    assert!(alias.contains("\r\nContent-Type: font/woff2\r\n"), "{alias}");
    assert!(alias.contains("immutable"), "{alias}");
    let hashed = super::super::assets::hashed_font(REGULAR).unwrap().to_string();
    assert_eq!(body(&alias), body(&get(&http, &hashed, &[])));
    assert_ne!(body(&alias), body(&get(&http, BOLD, &[])));
}
