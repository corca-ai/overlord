//! The log of an agent, asked for page by page.

use serde_json::{Value, json};

use super::http::Daemon;

#[test]
fn the_log_of_an_agent_is_read_from_where_its_last_scan_found_it() {
    let daemon = Daemon::new();
    for path in ["/api/log", "/api/log?pane=%250", "/api/log?pane=%259"] {
        assert_eq!(daemon.get(path).error(), (404, "no log".into()));
    }
    let transcript = crate::state_file("a-transcript");
    let record = json!({"type":"user","message":{"role":"user","content":"Hello"}});
    std::fs::write(&transcript, format!("{record}\n")).unwrap();
    daemon.0.found_for_tests(transcript.clone());
    let page = daemon.get("/api/log?pane=%250").json();
    assert_eq!(page["entries"][0]["text"], "Hello");
    let place =
        |name: &str, at: &Value| format!("/api/log?pane=%250&log={}&{name}={at}", page["log"].as_str().unwrap());
    assert_eq!(daemon.get(&place("after", &page["end"])).json()["entries"], json!([]));
    assert_eq!(
        daemon.get(&place("before", &page["end"])).json()["entries"],
        page["entries"]
    );
    std::fs::remove_file(transcript).unwrap();
    assert_eq!(daemon.get("/api/log?pane=%250").error(), (404, "no log".into()));
}
