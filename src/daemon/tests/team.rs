//! `overlord list`, and the name and project of a pane.

use std::sync::Arc;

use serde_json::json;

use super::http::Daemon;
use crate::tmux::fake;

#[test]
fn the_team_lists_agents_and_says_which_host_did_not_answer() {
    let mut daemon = Daemon::new();
    daemon.0.cfg.peers.push(("away".into(), "http://127.0.0.1:1".into()));
    let local = daemon.get("/api/team");
    assert_eq!(
        (local.status, local.json()["agents"].clone()),
        (200, json!([])),
        "no agents run here"
    );
    let all = daemon.get("/api/team?all=1").json();
    let own = &all["hosts"][0];
    assert_eq!((&own["host"], &own["agents"]), (&json!("mac"), &json!([])));
    assert!(own["capacity"]["cores"].is_u64() && own["accounts"].is_array(), "{own}");
    assert_eq!(all["hosts"][1], json!({ "host": "away", "agents": null }));
    fake::with(|t| t.silent = Some("list-panes"));
    daemon.0.invalidate_scan();
    assert_eq!(
        daemon.get("/api/team").status,
        503,
        "nothing is known, which is not nobody"
    );
}

#[test]
fn a_session_carries_the_name_and_project_of_its_pane() {
    let daemon = Daemon::new();
    fake::with(|t| {
        let options = "@overlord_project shop\n@overlord_name engine\n";
        t.options.insert(0, options.into());
    });
    let session = daemon.get("/api/sessions").json()["sessions"][0].clone();
    assert_eq!(
        (&session["name"], &session["project"]),
        (&json!("engine"), &json!("shop"))
    );
}

#[test]
fn the_command_finds_the_daemon_where_it_said_it_listens() {
    use crate::team::cli::{announce, list};
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let address = server.server_addr().to_ip().unwrap().to_string();
    // On Linux the daemon looks up who is connected to the port it was given.
    let daemon = Daemon::called("mac", &address, Vec::new());
    let http = Arc::new(daemon.0);
    assert_eq!(list(), 1, "no daemon yet");
    announce(&address);
    std::thread::spawn(move || {
        while let Ok(req) = server.recv() {
            http.handle(req);
        }
    });
    assert_eq!(list(), 0);
}
