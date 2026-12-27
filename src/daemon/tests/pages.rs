//! What a browser is given beside the answers of the API, and what it says of itself.

use serde_json::json;

use super::http::Daemon;

#[test]
fn the_page_and_what_belongs_to_it_are_served_as_what_they_are() {
    let daemon = Daemon::new();
    for (path, kind) in [
        ("/", "text/html"),
        ("/t/mac/1", "text/html"),
        ("/manifest.webmanifest", "application/manifest+json"),
        ("/sw.js", "text/javascript"),
        ("/icon-180.png", "image/png"),
        ("/vendor/inconsolata-3.5.1/OFL.txt", "text/plain"),
        ("/ext/theme.css", "text/css"),
    ] {
        let answer = daemon.get(path);
        let found = answer.header("Content-Type").unwrap_or_default().to_string();
        assert!(
            answer.status == 200 && found.starts_with(kind),
            "{path}: {} {found}",
            answer.status
        );
    }
    assert_eq!(daemon.get("/vendor/inconsolata-3.5.1/other").status, 404);
}

#[test]
fn a_device_that_cannot_be_called_is_refused() {
    let daemon = Daemon::new();
    let subscribe = |endpoint: &str, key: &str| {
        let body = json!({ "endpoint": endpoint, "p256dh": key, "auth": "AAAA" });
        daemon.post("/api/push/subscribe", &body).error()
    };
    assert_eq!(
        subscribe("http://push.example/x", "AAAA"),
        (400, "invalid push endpoint".into())
    );
    assert_eq!(
        subscribe("https://push.example/x", "AAAA"),
        (400, "invalid push key length".into())
    );
    let gone = daemon.post(
        "/api/push/unsubscribe",
        &json!({ "endpoint": "https://push.example/x" }),
    );
    assert_eq!(gone.json()["ok"], true, "it is not there either way");
}

/// An extension with a page of its own, added and switched on.
fn previewer(id: &str) {
    let dir = crate::state_file("sources").join(id);
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    let manifest =
        json!({ "api_version": 1, "id": id, "kind": "previewer", "entry": "ui/index.html", "globs": ["*.csv"] });
    std::fs::write(dir.join("extension.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("ui/index.html"), "<p>table</p>").unwrap();
    std::fs::write(dir.join("ui/mark.svg"), "<svg/>").unwrap();
    let run = |args: &[&str]| crate::ext::cli::run(&args.iter().map(ToString::to_string).collect::<Vec<_>>()).unwrap();
    run(&["add", dir.to_str().unwrap()]);
    run(&["enable", id]);
}

#[test]
fn the_page_of_an_extension_is_shut_in_and_only_its_own_files_are_given() {
    let daemon = Daemon::new();
    previewer("table");
    let known = daemon.post("/api/ext/reload", &json!({})).json();
    assert!(
        known["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == "table"),
        "{known}"
    );
    let page = daemon.get("/ext/table/ui/index.html");
    let policy = page.header("Content-Security-Policy").unwrap();
    assert!(
        policy.starts_with("sandbox allow-scripts;") && policy.contains("connect-src 'none'"),
        "{policy}"
    );
    let picture = daemon.get("/ext/table/ui/mark.svg");
    assert_eq!(picture.header("Content-Type"), Some("image/svg+xml"));
    assert!(
        !picture
            .header("Content-Security-Policy")
            .unwrap()
            .contains("allow-scripts")
    );
}

#[test]
fn an_extension_gives_nothing_but_the_files_it_has() {
    let daemon = Daemon::new();
    previewer("table");
    assert_eq!(daemon.get("/ext/table/ui/index.html").text(), "<p>table</p>");
    for path in [
        "/ext/table",
        "/ext/table/ui/none.js",
        "/ext/table/ui/%2e%2e/%2e%2e/x",
        "/ext/other/ui/index.html",
    ] {
        assert_eq!(daemon.get(path).status, 404, "{path}");
    }
}

#[test]
fn an_extension_is_switched_by_its_name_only() {
    let daemon = Daemon::new();
    previewer("table");
    let set = |body| daemon.post("/api/ext/config", &body);
    assert_eq!(
        set(json!({ "id": "none", "enabled": true })).error(),
        (400, "unknown extension \"none\"".into())
    );
    assert_eq!(set(json!({ "id": "table", "surprise": 1 })).status, 400);
    assert_eq!(set(json!({ "id": "table", "enabled": false })).status, 200);
    assert_eq!(daemon.get("/ext/table/ui/index.html").status, 404, "switched off");
    assert!(daemon.get("/api/capabilities").json()["voice"].is_boolean());
}
