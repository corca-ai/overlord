//! In which terminal a thread is open. Every Codex TUI offers its server tools of its own on a
//! loopback port, so the port that a thread was given names the process that opened it.

use serde_json::{Value, json};
use std::io;
use std::path::Path;
use std::time::Duration;

use super::Server;

/// The server first tries a port that nobody listens on any more, for over a second.
const PATIENCE: Duration = Duration::from_secs(3);
/// What the TUI calls its tools.
const TOOLS: &str = "codex_tui";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seat {
    /// The TUI that opened the thread listens there on 127.0.0.1.
    Port(u16),
    /// Another thread started it. It has the port of that one, but does not speak for it.
    Subagent,
    /// The thread is not loaded, or its client has no such port.
    Unknown,
}

fn port_of(servers: &Value) -> Option<u16> {
    let tools = servers["data"].as_array()?.iter().find(|s| s["name"] == TOOLS)?;
    tools["httpOrigin"]
        .as_str()?
        .strip_prefix("http://127.0.0.1:")?
        .parse()
        .ok()
}

impl Server {
    pub(super) fn seat(&mut self, id: &str) -> io::Result<Seat> {
        let read = self.ask("thread/read", &json!({ "threadId": id }))?;
        if read["thread"]["parentThreadId"].is_string() {
            return Ok(Seat::Subagent);
        }
        let which = json!({ "threadId": id, "serverName": TOOLS, "detail": "toolsAndAuthOnly" });
        let servers = self.ask("mcpServerStatus/list", &which)?;
        Ok(port_of(&servers).map_or(Seat::Unknown, Seat::Port))
    }
}

/// Asked over a connection of its own: a slow answer must not cost the states theirs.
pub fn seat(codex_home: &Path, id: &str) -> io::Result<Seat> {
    let mut server = Server::connect(&super::address(codex_home))?;
    server.socket.be_patient(PATIENCE)?;
    server.seat(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loopback_port_of_the_terminal_itself_counts() {
        let port = |name: &str, origin: Value| port_of(&json!({ "data": [{ "name": name, "httpOrigin": origin }] }));
        assert_eq!(port(TOOLS, json!("http://127.0.0.1:49444")), Some(49444));
        assert_eq!(port("other", json!("http://127.0.0.1:49444")), None);
        assert_eq!(port(TOOLS, json!("http://192.0.2.1:49444")), None);
        assert_eq!(port(TOOLS, json!("http://127.0.0.1:99999")), None);
        assert_eq!(port(TOOLS, Value::Null), None);
        assert_eq!(port_of(&Value::Null), None);
    }
}
