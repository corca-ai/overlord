//! tmux control-mode client, wake self-pipe, and response block parser.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Target;
use crate::fs_util::lock;
use crate::tmux;

const MAX_BUFFER: usize = 2 * 1024 * 1024;
const REDRAW: u8 = 1;
const CLOSE: u8 = 2;
const PROBE: u8 = 3;
/// How long after input for a pane its program may still copy to its viewers' clipboards.
const ASKED: Duration = Duration::from_secs(4);

// Wake only on actual input: copy-mode scrolling emits no %output event.
// A nonblocking self-pipe joins the tmux fd in poll(), without idle polling.
struct Wake {
    pane: String,
    viewer: String,
    stream: UnixStream,
    input: Option<Instant>,
}

fn signals() -> &'static Mutex<HashMap<i32, Wake>> {
    static SIGNALS: OnceLock<Mutex<HashMap<i32, Wake>>> = OnceLock::new();
    SIGNALS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate(pane: &str) {
    for wake in lock(signals()).values_mut() {
        if wake.pane == pane {
            let _ = wake.stream.write(&[REDRAW]);
        }
    }
}

/// Input for the pane is about to be sent. What its program copies next is taken for the
/// answer to it, and passed on to the viewers.
pub fn expect_copy(pane: &str) {
    for wake in lock(signals()).values_mut().filter(|wake| wake.pane == pane) {
        wake.input = Some(Instant::now());
    }
}

/// The page says it has closed this viewer's stream. A dead connection is otherwise
/// noticed only when a heartbeat write fails, 5-10 s later; until then it holds one
/// of the few viewer slots, which quick swiping through panes would exhaust.
pub fn close(viewer: &str) {
    for wake in lock(signals()).values_mut() {
        if wake.viewer == viewer {
            let _ = wake.stream.write(&[CLOSE]);
        }
    }
}

/// Has every viewer write to its page, which shows the connections that are dead.
pub(super) fn probe() {
    for wake in lock(signals()).values_mut() {
        let _ = wake.stream.write(&[PROBE]);
    }
}

pub(super) struct Control {
    /// Its page is to be written to.
    pub(super) probed: bool,
    wake: UnixStream,
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    bytes: Vec<u8>,
    read_buf: Vec<u8>,
}

impl Control {
    fn spawn_control(session: &str) -> io::Result<Child> {
        tmux::client()
            .args(["-u", "-C", "attach-session", "-E", "-f", "ignore-size", "-t", session])
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    }

    pub(super) fn open(target: &Target, viewer: &str) -> io::Result<Self> {
        // -E: do not update the user's session environment. No select/resize/
        // send-keys/pipe-pane commands: the observer must not disturb the TUI.
        // Do NOT set read-only: if this is the only attached client, tmux also
        // rejects send-keys from independent CLI clients (including our input API).
        // Display-only is enforced by the two fixed commands in capture(), not
        // by a tmux flag that changes the user's ability to control the pane.
        // Fallible setup comes first: once the client is spawned, only Drop reaps it.
        let (wake, signal) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        signal.set_nonblocking(true)?;
        let mut child = Self::spawn_control(&target.session)?;
        let input = child.stdin.take().ok_or_else(|| io::Error::other("missing stdin"))?;
        let output = child.stdout.take().ok_or_else(|| io::Error::other("missing stdout"))?;
        lock(signals()).insert(
            wake.as_raw_fd(),
            Wake {
                pane: target.pane.clone(),
                viewer: viewer.into(),
                stream: signal,
                input: None,
            },
        );
        let mut c = Self {
            probed: false,
            wake,
            child,
            input,
            output,
            bytes: Vec::new(),
            read_buf: vec![0u8; 65536],
        };
        if unsafe { libc::fcntl(c.output.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        c.input.flush()?;
        Ok(c)
    }

    pub(super) fn copy_expected(&self) -> bool {
        lock(signals())
            .get(&self.wake.as_raw_fd())
            .and_then(|wake| wake.input)
            .is_some_and(|at| at.elapsed() < ASKED)
    }

    pub(super) fn capture(&mut self, pane: &str) -> io::Result<()> {
        // Identifiers come from list-panes and were validated, never request text.
        // Pipeline both commands on one line so tmux executes them atomically in one
        // server tick — cursor/size metadata and screen text always describe the same frame.
        writeln!(
            self.input,
            "display-message -p -t {pane} '#{{session_id}}|#{{||:#{{window_linked}},#{{session_grouped}}}}|{}' ; capture-pane -p -e -N -t {pane}",
            tmux::SCREEN_FORMAT
        )?;
        self.input.flush()
    }

    pub(super) fn screen(&mut self, pane: &str, info: &tmux::ScreenInfo) -> io::Result<()> {
        writeln!(self.input, "capture-pane -p -e -N {} -t {pane}", info.rows())?;
        self.input.flush()
    }

    fn poll_ready(&self, timeout: Duration) -> io::Result<(bool, bool)> {
        let mut fds = [
            libc::pollfd {
                fd: self.output.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: self.wake.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        let ms = timeout.as_millis().clamp(1, i32::MAX as u128) as i32;
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, ms) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted {
                Ok((false, false))
            } else {
                Err(e)
            };
        }
        Ok((rc > 0 && fds[0].revents != 0, rc > 0 && fds[1].revents != 0))
    }

    fn drain_lines(&mut self) -> Vec<String> {
        let end = self.bytes.iter().rposition(|c| *c == b'\n').map(|n| n + 1).unwrap_or(0);
        let lines = self.bytes[..end]
            .split_inclusive(|c| *c == b'\n')
            .map(|l| String::from_utf8_lossy(&l[..l.len() - 1]).into_owned())
            .collect();
        self.bytes.drain(..end);
        lines
    }

    /// Whether the pane is to be looked at.
    fn take_signals(&mut self) -> io::Result<bool> {
        let mut signals = [0; 64];
        let n = self.wake.read(&mut signals).unwrap_or(0);
        let signals = &signals[..n];
        if signals.contains(&CLOSE) {
            return Err(io::Error::other("viewer closed"));
        }
        self.probed |= signals.contains(&PROBE);
        Ok(signals.contains(&REDRAW))
    }

    pub(super) fn read_lines(&mut self, timeout: Duration) -> io::Result<(Vec<String>, bool)> {
        let (out_ready, signalled) = self.poll_ready(timeout)?;
        let invalidated = signalled && self.take_signals()?;
        if !out_ready {
            return Ok((Vec::new(), invalidated));
        }
        loop {
            match self.output.read(&mut self.read_buf) {
                Ok(0) => return Err(io::Error::other("tmux observer closed")),
                Ok(n) => {
                    self.bytes.extend_from_slice(&self.read_buf[..n]);
                    // The rest of a flood stays in the pipe until these lines are dealt with.
                    if n < self.read_buf.len() || self.bytes.len() >= MAX_BUFFER {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        let lines = self.drain_lines();
        if self.bytes.len() >= MAX_BUFFER {
            return Err(io::Error::other("tmux notification too large"));
        }
        Ok((lines, invalidated))
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        lock(signals()).remove(&self.wake.as_raw_fd());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Attach,
    Size,
    Screen,
    ScrolledScreen,
}

pub(super) struct Parser {
    pub(super) pending: VecDeque<Kind>,
    pub(super) block: Option<(String, String)>,
}

impl Parser {
    pub(super) fn new() -> Self {
        Self {
            pending: VecDeque::from([Kind::Attach]),
            block: None,
        }
    }

    // Command block contents are literal: even lines starting with %output or
    // %begin are screen data, not notifications. Match the full end marker.
    pub(super) fn line(&mut self, line: &str) -> io::Result<Option<(Kind, String)>> {
        if let Some((id, body)) = self.block.as_mut() {
            let (ended, failed) = (line.strip_prefix("%end "), line.strip_prefix("%error "));
            // Attaching comes first. After it, what a hook of the user answers is no answer to us.
            let ours = matches!(self.pending.front(), Some(Kind::Attach)) || crate::tmux::link::answers_us(id);
            if !ours && (ended == Some(id.as_str()) || failed == Some(id.as_str())) {
                self.block = None;
                return Ok(None);
            }
            if ended == Some(id.as_str()) {
                let mut body = self.block.take().map_or_else(String::new, |(_, b)| b);
                body.pop(); // capture's final newline, not terminal whitespace
                let kind = self
                    .pending
                    .pop_front()
                    .ok_or_else(|| io::Error::other("unsolicited tmux response"))?;
                return Ok(Some((kind, body)));
            }
            if failed == Some(id.as_str()) {
                return Err(io::Error::other("tmux command failed"));
            }
            body.push_str(line);
            body.push('\n');
            if body.len() > MAX_BUFFER {
                return Err(io::Error::other("tmux snapshot too large"));
            }
        } else if let Some(id) = line.strip_prefix("%begin ") {
            self.block = Some((id.to_string(), String::new()));
        }
        Ok(None)
    }
}

pub(super) fn output_of<'a>(line: &'a str, pane: &str) -> Option<&'a str> {
    let (from, data) = line.strip_prefix("%output ")?.split_once(' ')?;
    (from == pane).then_some(data)
}

pub(super) fn dirty_event(line: &str, pane: &str) -> bool {
    output_of(line, pane).is_some()
        || line.starts_with("%layout-change ")
        || line.starts_with("%window-pane-changed ")
        || line.starts_with("%pane-mode-changed ")
        || line.starts_with("%window-close ")
        // All that tells of a window that went to another session.
        || line.starts_with("%unlinked-window-close ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOD: usize = 6 * 1024 * 1024;

    fn flood() -> Child {
        std::process::Command::new("sh")
            .args(["-c", &format!("yes '%output %9 flood' | head -c {FLOOD}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn a_flood_of_output_is_read_in_parts() {
        let mut child = flood();
        let (input, output) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        assert!(unsafe { libc::fcntl(output.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } >= 0);
        let (wake, _signal) = UnixStream::pair().unwrap();
        let mut control = Control {
            probed: false,
            wake,
            child,
            input,
            output,
            bytes: Vec::new(),
            read_buf: vec![0u8; 4096],
        };
        let mut read = 0;
        let end = loop {
            match control.read_lines(Duration::from_secs(5)) {
                Ok((lines, _)) => {
                    let part: usize = lines.iter().map(|l| l.len() + 1).sum();
                    assert!(part <= MAX_BUFFER + 4096, "{part}");
                    read += part;
                }
                Err(e) => break e,
            }
        };
        assert_eq!(end.to_string(), "tmux observer closed");
        assert!(read > 2 * MAX_BUFFER, "{read}");
    }
}
