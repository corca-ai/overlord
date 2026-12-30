//! `overlord list`. All it does is ask the daemon of this host, which knows the other hosts.

use serde_json::{Value, json};

use super::listing::listing;
use crate::push_http::HttpClient;

const DONE: i32 = 0;
const FAILED: i32 = 1;

/// All other hosts together may take a little longer than one of them.
const PATIENCE_MS: i64 = 10_000;

/// Leaves word where the daemon of this account listens, for the command to find it.
pub fn announce(listen: &str) {
    let word = json!({ "listen": listen });
    if let Err(e) = crate::fs_util::write_atomic(&crate::state_file("daemon.json"), word.to_string().as_bytes()) {
        eprintln!("overlord: daemon.json: {e}");
    }
}

fn daemon_url() -> String {
    let told = std::fs::read(crate::state_file("daemon.json")).ok();
    let told = told.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let listen = told.as_ref().and_then(|v| v["listen"].as_str());
    let port = listen.and_then(|l| l.rsplit(':').next()).unwrap_or("7377");
    format!("http://127.0.0.1:{port}")
}

fn say(problem: &str) {
    eprintln!("overlord: {problem}");
}

fn ask() -> Option<Value> {
    let body = HttpClient::new()?.get(&(daemon_url() + "/api/team?all=1"), PATIENCE_MS)?;
    serde_json::from_slice(&body).ok()
}

pub fn list() -> i32 {
    let Some(answer) = ask() else {
        say("the daemon on this machine does not answer");
        return FAILED;
    };
    let (table, silent) = listing(&answer, crate::now_ms());
    print!("{table}");
    if table.is_empty() {
        say("no agents found");
    }
    for host in silent {
        say(&format!("could not ask {host}; its agents are not listed"));
    }
    DONE
}
