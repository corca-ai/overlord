//! The stream speaks tmux's control protocol. Whether it does so correctly only a real tmux
//! can say, so this test has one, on a socket of its own.

use super::*;
use crate::tmux::fake;
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, channel};

struct Wire(Sender<String>);

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let _ = self.0.send(String::from_utf8_lossy(buf).into_owned());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A connection that takes the first screen and is then dead.
struct Dead(Sender<String>, bool);

impl Write for Dead {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.1 {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        self.1 = buf.windows(6).any(|part| part == b"screen");
        let _ = self.0.send(String::from_utf8_lossy(buf).into_owned());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The live view of `%0`, on a thread of its own: what it sends, and how it ended.
fn watch_pane(server: &fake::Server) -> (Receiver<String>, std::thread::JoinHandle<String>) {
    let (tx, events) = channel();
    (events, watch_into(server, Box::new(Wire(tx))))
}

fn watch_into(server: &fake::Server, writer: Box<dyn Write + Send>) -> std::thread::JoinHandle<String> {
    let pid = tmux::run(&["display-message", "-p", "-t", "%0", "#{pane_pid}"]).unwrap();
    let pid = pid.trim().parse().unwrap();
    let target = Target {
        pane: "%0".into(),
        session: "$0".into(),
        pid,
        started: procs::bsd_info(pid).unwrap().start_secs,
    };
    let socket = server.socket.clone();
    std::thread::spawn(move || {
        fake::install(fake::Backend::Socket(socket.clone()));
        let control = Control::open(&target, &socket).unwrap();
        let mut out = Sse::from_writer(writer).unwrap();
        watch(control, &target, Manner::asked(None, false), &mut out)
            .unwrap_err()
            .to_string()
    })
}

fn wait_for(events: &Receiver<String>, wanted: &[&str]) -> String {
    let mut seen = Vec::new();
    while let Ok(event) = events.recv_timeout(Duration::from_secs(10)) {
        if wanted.iter().all(|w| event.contains(w)) {
            return event;
        }
        seen.push(event);
    }
    unreachable!("no {wanted:?} in {seen:?}")
}

#[test]
fn a_viewer_sees_the_screen_what_is_typed_and_what_is_copied() {
    let Some(server) = fake::Server::start("stream") else {
        return;
    };
    let (events, watcher) = watch_pane(&server);
    wait_for(&events, &["event: screen", "\"width\":120", "\"height\":40"]);
    // The terminal echoes it: the program itself only sleeps.
    tmux::send_bytes("%0", "héllo".as_bytes()).unwrap();
    wait_for(&events, &["event: screen", "héllo"]);
    // Older versions do not say that there is a new buffer.
    let version = tmux::run(&["display-message", "-p", "#{version}"]).unwrap();
    if !version.starts_with("3.2") && !version.starts_with("3.3") {
        expect_copy("%0");
        tmux::run(&["set-buffer", "picked"]).unwrap();
        wait_for(&events, &["event: copy", "{\"text\":\"picked\"}"]);
    }
    close(&server.socket);
    assert_eq!(watcher.join().unwrap(), "viewer closed");
}

#[test]
fn a_view_ends_when_its_pane_goes_to_another_session() {
    for whole_window in [false, true] {
        let Some(server) = fake::Server::start(if whole_window { "moved-window" } else { "moved-pane" }) else {
            return;
        };
        tmux::run(&["new-session", "-d", "-s", "other", "sleep 600"]).unwrap();
        tmux::run(&["new-window", "-d", "-t", "$0:", "sleep 600"]).unwrap();
        if !whole_window {
            tmux::run(&["split-window", "-d", "-t", "%0", "sleep 600"]).unwrap();
        }
        let (events, watcher) = watch_pane(&server);
        wait_for(&events, &["event: screen"]);
        tmux::run(&["join-pane", "-d", "-s", "%0", "-t", "%1"]).unwrap();
        assert_eq!(watcher.join().unwrap(), "pane moved to another session");
    }
}

#[test]
fn a_viewer_whose_connection_is_dead_is_found_by_writing_to_it() {
    let Some(server) = fake::Server::start("dead") else {
        return;
    };
    let (tx, events) = channel();
    let watcher = watch_into(&server, Box::new(Dead(tx, false)));
    wait_for(&events, &["event: screen"]);
    // The heartbeat would tell only after 20 seconds.
    let found = (0..50).any(|_| {
        control::probe();
        std::thread::sleep(Duration::from_millis(40));
        watcher.is_finished()
    });
    assert!(found);
    assert_eq!(watcher.join().unwrap(), "sse writer closed");
}
