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
    let pid = tmux::run(&["display-message", "-p", "-t", "%0", "#{pane_pid}"]).unwrap();
    let pid = pid.trim().parse().unwrap();
    let target = Target {
        pane: "%0".into(),
        session: "$0".into(),
        pid,
        started: procs::bsd_info(pid).unwrap().start_secs,
    };
    let (tx, events) = channel();
    let socket = server.socket.clone();
    let watcher = std::thread::spawn(move || {
        fake::install(fake::Backend::Socket(socket));
        let control = Control::open(&target, "phone").unwrap();
        let mut out = Sse::from_writer(Box::new(Wire(tx))).unwrap();
        watch(control, &target, FRAME, &mut out).unwrap_err().to_string()
    });
    wait_for(&events, &["event: screen", "\"width\":120", "\"height\":40"]);
    // The terminal echoes it: the program itself only sleeps.
    tmux::send_bytes("%0", "héllo".as_bytes()).unwrap();
    wait_for(&events, &["event: screen", "héllo"]);
    expect_copy("%0");
    tmux::run(&["set-buffer", "picked"]).unwrap();
    wait_for(&events, &["event: copy", "{\"text\":\"picked\"}"]);
    close("phone");
    assert_eq!(watcher.join().unwrap(), "viewer closed");
}
