//! Asks Codex's own app server what a thread is doing. The Codex TUIs of a host share that
//! server, so it knows what they show: also that one waits for an approval, which no file
//! tells. It does not know the threads of a TUI that runs without it, as one started with
//! `--no-daemon` or a setting of its own (`-c`) does. Only reads: a thread is neither resumed nor followed, so nothing is sent for it and
//! no approval is ever asked of Overlord.

mod seat;
mod socket;

pub use seat::{Seat, seat};
use serde_json::{Value, json};
use socket::Socket;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::fs_util::lock;

const PATIENCE: Duration = Duration::from_millis(400);
/// How long to do without a server that did not answer, such as one being updated.
const RETRY: Duration = Duration::from_secs(20);
/// Messages that may come before an answer.
const MAX_SKIPPED: usize = 200;
/// Sent to every client and of no use here.
const UNWANTED: [&str; 3] = ["account/updated", "remoteControl/status/changed", "thread/goal/updated"];

fn address(codex_home: &Path) -> PathBuf {
    codex_home.join("app-server-control/app-server-control.sock")
}

struct Server {
    socket: Socket,
    asked: u64,
}

struct Slot {
    server: Option<Server>,
    retry: Option<Instant>,
}

static SLOT: Mutex<Slot> = Mutex::new(Slot {
    server: None,
    retry: None,
});

fn state_of(status: &Value) -> Option<&'static str> {
    match status["type"].as_str()? {
        "idle" => Some("idle"),
        "systemError" => Some("error"),
        "active" if status["activeFlags"].as_array().is_some_and(|f| !f.is_empty()) => Some("needs_you"),
        "active" => Some("working"),
        _ => None,
    }
}

impl Server {
    fn connect(socket: &Path) -> io::Result<Self> {
        // The name is a link into a folder others may write to.
        let socket = socket.canonicalize()?;
        // SAFETY: `geteuid` has no preconditions.
        if socket.metadata()?.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::other("another user's server"));
        }
        Self::greet(UnixStream::connect(socket)?)
    }

    fn greet(stream: UnixStream) -> io::Result<Self> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut server = Self {
            socket: Socket::greet(stream)?,
            asked: 0,
        };
        let me = json!({
            "clientInfo": { "name": "overlord", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "optOutNotificationMethods": UNWANTED },
        });
        server.ask("initialize", &me)?;
        server.socket.send(&json!({ "method": "initialized" }).to_string())?;
        Ok(server)
    }

    /// The result, or null where the server knows no answer.
    fn ask(&mut self, method: &str, params: &Value) -> io::Result<Value> {
        self.asked += 1;
        let request = json!({ "id": self.asked, "method": method, "params": params });
        self.socket.send(&request.to_string())?;
        for _ in 0..MAX_SKIPPED {
            let mut message: Value = serde_json::from_slice(&self.socket.receive()?)?;
            if message["id"] == self.asked && message.get("method").is_none() {
                return Ok(message["result"].take());
            }
        }
        Err(io::Error::other("no answer"))
    }

    /// A title has room for only the first part of an id.
    fn whole_id(&mut self, id: &str) -> io::Result<Option<String>> {
        if id.len() == 36 {
            return Ok(Some(id.into()));
        }
        let loaded = self.ask("thread/loaded/list", &json!({}))?;
        let mut matching = loaded["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|whole| whole.starts_with(id));
        let found = matching.next().map(String::from);
        Ok(found.filter(|_| matching.next().is_none()))
    }

    fn thread_state(&mut self, id: &str) -> io::Result<Option<&'static str>> {
        let Some(id) = self.whole_id(id)? else {
            return Ok(None);
        };
        let read = self.ask("thread/read", &json!({ "threadId": id }))?;
        Ok(state_of(&read["thread"]["status"]))
    }
}

/// What the thread does right now; nothing without a server that has it loaded.
pub fn thread_state(codex_home: &Path, id: &str) -> Option<&'static str> {
    let mut slot = lock(&SLOT);
    if slot.server.is_none() {
        if slot.retry.is_some_and(|at| at > Instant::now()) {
            return None;
        }
        slot.server = Server::connect(&address(codex_home)).ok();
    }
    let state = slot.server.as_mut().map(|server| server.thread_state(id));
    let Some(Ok(state)) = state else {
        slot.server = None;
        slot.retry = Some(Instant::now() + RETRY);
        return None;
    };
    if !crate::lookers::anyone() {
        slot.server = None;
    }
    state
}

pub fn close() {
    lock(&SLOT).server = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const ID: &str = "01a2a172-aaaa-7bbb-8ccc-0123456789ab";
    const CHILD: &str = "01a2a172-cccc-7bbb-8ccc-0123456789ab";

    /// Reads one masked message of a client.
    fn heard(stream: &mut UnixStream) -> Option<Value> {
        let mut head = [0; 2];
        stream.read_exact(&mut head).ok()?;
        let mut size = usize::from(head[1] & 0x7f);
        if size == 126 {
            let mut n = [0; 2];
            stream.read_exact(&mut n).ok()?;
            size = usize::from(u16::from_be_bytes(n));
        }
        let (mut mask, mut data) = ([0; 4], vec![0; size]);
        stream.read_exact(&mut mask).ok()?;
        stream.read_exact(&mut data).ok()?;
        data.iter_mut().zip(mask.iter().cycle()).for_each(|(b, m)| *b ^= m);
        Some(serde_json::from_slice(&data).unwrap_or(Value::Null))
    }

    fn say(stream: &mut UnixStream, head: u8, text: &str) {
        let mut frame = vec![head, 126];
        frame.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
        frame.extend(text.as_bytes());
        stream.write_all(&frame).unwrap();
    }

    fn result(method: &str, thread: &Value, status: &Value) -> Value {
        match method {
            "thread/loaded/list" => json!({ "data": [ID] }),
            "thread/read" if *thread == ID => json!({ "thread": { "status": status } }),
            "thread/read" if *thread == CHILD => {
                json!({ "thread": { "parentThreadId": ID } })
            }
            "thread/read" => Value::Null,
            "mcpServerStatus/list" if *thread == ID => {
                json!({ "data": [{ "name": "codex_tui", "httpOrigin": "http://127.0.0.1:49444" }] })
            }
            "mcpServerStatus/list" => Value::Null,
            _ => json!({}),
        }
    }

    /// A server with one thread, which it reports in `status`.
    fn serve(mut stream: UnixStream, status: &Value) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n").unwrap();
        while let Some(request) = heard(&mut stream) {
            let Some(method) = request["method"].as_str().filter(|_| request.get("id").is_some()) else {
                continue;
            };
            let result = result(method, &request["params"]["threadId"], status);
            say(&mut stream, 0x89, "still there?");
            say(&mut stream, 0x81, r#"{"method":"configWarning","params":{}}"#);
            let answer = json!({ "id": request["id"], "result": result }).to_string();
            let (first, rest) = answer.split_at(7);
            say(&mut stream, 0x01, first);
            say(&mut stream, 0x80, rest);
        }
    }

    fn with_server<T>(status: &Value, ask: impl FnOnce(&mut Server) -> io::Result<T>) -> T {
        let (ours, theirs) = UnixStream::pair().unwrap();
        std::thread::scope(|s| {
            s.spawn(|| serve(theirs, status));
            ask(&mut Server::greet(ours).unwrap()).unwrap()
        })
    }

    fn ask(status: Value, id: &str) -> Option<&'static str> {
        with_server(&status, |server| server.thread_state(id))
    }

    #[test]
    fn a_thread_is_open_where_its_terminal_listens() {
        let seat = |id: &str| with_server(&Value::Null, |server| server.seat(id));
        assert_eq!(seat(ID), Seat::Port(49444));
        assert_eq!(seat(CHILD), Seat::Subagent);
        assert_eq!(seat("ffffffff-aaaa-7bbb-8ccc-0123456789ab"), Seat::Unknown);
    }

    #[test]
    fn a_thread_is_what_the_server_says_it_is() {
        for (status, state) in [
            (json!({"type": "idle"}), Some("idle")),
            (json!({"type": "active", "activeFlags": []}), Some("working")),
            (
                json!({"type": "active", "activeFlags": ["waitingOnApproval"]}),
                Some("needs_you"),
            ),
            (json!({"type": "systemError"}), Some("error")),
            (json!({"type": "notLoaded"}), None),
        ] {
            assert_eq!(ask(status, ID), state);
        }
    }

    #[test]
    fn a_shortened_id_is_completed_and_an_unknown_one_is_nothing() {
        let idle = || json!({"type": "idle"});
        assert_eq!(ask(idle(), &ID[..29]), Some("idle"));
        assert_eq!(ask(idle(), "01a2a172-aaaa-7bbb-8ccc-99999"), None);
        assert_eq!(ask(idle(), "ffffffff-aaaa-7bbb-8ccc-0123456789ab"), None);
    }

    #[test]
    fn a_silent_or_strange_server_is_given_up() {
        let (ours, _silent) = UnixStream::pair().unwrap();
        assert!(Server::greet(ours).is_err());
        let (ours, mut strange) = UnixStream::pair().unwrap();
        strange.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n").unwrap();
        assert!(Server::greet(ours).is_err());
        assert_eq!(thread_state(&crate::state_file("no-codex"), ID), None);
    }
}
