//! Files of a project, read, saved and shown through the API.
use serde_json::json;

use super::http::{Daemon, Shell};

#[test]
fn a_file_is_read_and_saved_unless_it_changed_meanwhile() {
    let daemon = Daemon::new();
    let dir = crate::state_file("project");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("note.md"), "one").unwrap();
    let _shell = Shell::in_dir(&dir);
    let read = daemon.get("/api/file?pane=%250&path=note.md");
    assert_eq!((read.status, read.text().as_str()), (200, "one"));
    let tag = read.header("ETag").unwrap();
    let save = |content: &str, tag: &str| {
        let body = json!({"pane": "%0", "path": "note.md", "content": content, "expected_etag": tag});
        daemon.post("/api/file", &body)
    };
    assert_eq!(save("two", tag).status, 200);
    let stale = save("three", tag);
    assert_eq!((stale.status, stale.json()["conflict"].as_bool()), (409, Some(true)));
    assert_eq!(std::fs::read_to_string(dir.join("note.md")).unwrap(), "two");
    assert_eq!(daemon.get("/api/file?pane=%250&path=none.md").status, 404);
    assert_eq!(
        daemon.get("/api/file?pane=%250&path=none.md&meta=1").json(),
        json!({"exists": false})
    );
    let listed = daemon.get("/api/files?pane=%250").json();
    assert_eq!(listed["entries"][0]["name"], "note.md");
    assert_eq!(daemon.get("/api/git-status?pane=%250").json()["is_repo"], false);
    assert_eq!(daemon.get("/api/git-diff?pane=%250").status, 400);
}

#[test]
fn an_html_file_is_shown_only_with_the_token_and_without_the_dashboards_rights() {
    let daemon = Daemon::new();
    let dir = crate::state_file("project");
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("page.html");
    std::fs::write(&page, "<html><head></head><body>hi</body></html>").unwrap();
    let _shell = Shell::in_dir(&dir);
    let meta = daemon.get("/api/file?pane=%250&path=page.html&meta=1").json();
    let shown = daemon.get(&format!(
        "/view/{}/0{}",
        meta["view_token"].as_str().unwrap(),
        page.display()
    ));
    assert!(shown.status == 200 && shown.text().contains("hi"), "{}", shown.text());
    let policy = shown.header("Content-Security-Policy").unwrap();
    assert!(
        policy.contains("sandbox") && !policy.contains("allow-same-origin"),
        "{policy}"
    );
    assert!(policy.contains("connect-src 'none'"), "{policy}");
}

#[test]
fn a_sandboxed_page_may_load_code_but_not_read_other_files() {
    let daemon = Daemon::new();
    let dir = crate::state_file("project");
    std::fs::create_dir_all(&dir).unwrap();
    let _shell = Shell::in_dir(&dir);
    let token = &daemon.0.view_token;
    for (name, readable) in [
        ("app.js", true),
        ("app.css", true),
        ("data.json", false),
        ("notes.md", false),
        ("shot.png", false),
        ("page.html", false),
    ] {
        std::fs::write(dir.join(name), "x").unwrap();
        let url = format!("/view/{token}/0{}", dir.join(name).display());
        let answer = daemon.get_with(&url, &[("Origin", "null")]);
        assert_eq!(answer.status, 200, "{name}");
        let allowed = answer.header("Access-Control-Allow-Origin");
        assert_eq!(allowed, readable.then_some("*"), "{name}");
    }
}

#[test]
fn a_page_in_another_encoding_names_it_itself() {
    let daemon = Daemon::new();
    let dir = crate::state_file("project");
    std::fs::create_dir_all(&dir).unwrap();
    let _shell = Shell::in_dir(&dir);
    let kind = |bytes: &[u8]| {
        std::fs::write(dir.join("page.html"), bytes).unwrap();
        let url = format!("/view/{}/0{}/page.html", daemon.0.view_token, dir.display());
        daemon.get(&url).header("Content-Type").unwrap().to_string()
    };
    assert_eq!(kind("<p>안녕".as_bytes()), "text/html; charset=utf-8");
    assert_eq!(kind(b"<meta charset=euc-kr><p>\xbe\xc8\xb3\xe7"), "text/html");
}
