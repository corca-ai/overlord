//! One tmux client that stays to list the panes. Starting a tmux process for every look costs
//! several times as much CPU as all the rest of the look. It attaches in control mode, like
//! the live view, without a size, without output, and only while somebody looks.

use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::fs_util::lock;

/// tmux answers within a millisecond; one that does not is asked through a new process.
const PATIENCE: Duration = Duration::from_secs(1);
/// How long to do without the link after it broke, such as when its session was closed.
const RETRY: Duration = Duration::from_secs(20);

type Answer = Result<String, String>;

pub(super) struct Link {
    child: Child,
    input: ChildStdin,
    answers: Receiver<Answer>,
}

struct Slot {
    link: Option<Link>,
    retry: Option<Instant>,
}

static SLOT: Mutex<Slot> = Mutex::new(Slot {
    link: None,
    retry: None,
});

/// Passes on what each command answers. Everything between the answers is notifications.
fn read_answers(output: ChildStdout, answers: &Sender<Answer>) {
    let mut output = BufReader::new(output);
    let mut block: Option<(String, String)> = None;
    let mut line = Vec::new();
    while output.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let text = String::from_utf8_lossy(&line);
        let text = text.strip_suffix('\n').unwrap_or(&text);
        block = match block.take() {
            None => text.strip_prefix("%begin ").map(|id| (id.to_string(), String::new())),
            Some((id, body)) if text.strip_prefix("%end ") == Some(id.as_str()) => {
                if answers.send(Ok(body)).is_err() {
                    return;
                }
                None
            }
            Some((id, body)) if text.strip_prefix("%error ") == Some(id.as_str()) => {
                if answers.send(Err(body.trim().to_string())).is_err() {
                    return;
                }
                None
            }
            Some((id, body)) => Some((id, body + text + "\n")),
        };
        line.clear();
    }
}

impl Link {
    pub(super) fn open() -> io::Result<Self> {
        // The session tmux itself would choose, so the order of the user's sessions stays.
        let chosen = super::run(&["display-message", "-p", "#{session_id} #{destroy-unattached}"]);
        let chosen = chosen.map_err(io::Error::other)?;
        let (session, destroy) = chosen.trim().split_once(' ').unwrap_or((chosen.trim(), ""));
        // Such a session ends when its user leaves it, but not while this client is there.
        if !crate::live::valid_id(session, '$') || !matches!(destroy, "" | "0" | "off") {
            return Err(io::Error::other("no session to attach to"));
        }
        let mut child = super::client()
            .args(["-u", "-C", "attach-session", "-E", "-f", "ignore-size,no-output"])
            .args(["-t", session])
            .env_remove("TMUX")
            .env_remove("TMUX_PANE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("missing pipes"));
        };
        let (sender, answers) = channel();
        let link = Self { child, input, answers };
        std::thread::Builder::new()
            .name("tmux-link".into())
            .stack_size(256 * 1024)
            .spawn(move || read_answers(output, &sender))?;
        // The first answer is that of attaching.
        link.answer()?;
        Ok(link)
    }

    fn answer(&self) -> io::Result<String> {
        self.answers
            .recv_timeout(PATIENCE)
            .map_err(io::Error::other)?
            .map_err(io::Error::other)
    }

    /// `format` is one of this program's own and has no quotes.
    pub(super) fn list_panes(&mut self, format: &str) -> io::Result<String> {
        writeln!(self.input, "list-panes -a -F '{format}'")?;
        self.input.flush()?;
        self.answer()
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Lists the panes, through the link if there is one.
pub(super) fn list_panes(format: &str) -> Result<String, String> {
    let mut slot = lock(&SLOT);
    if let Some(link) = &mut slot.link {
        if let Ok(panes) = link.list_panes(format) {
            return Ok(panes);
        }
        slot.link = None;
        slot.retry = Some(Instant::now() + RETRY);
    }
    let panes = super::run(&["list-panes", "-a", "-F", format])?;
    // Only now is there certainly a server: attaching would start one.
    if crate::lookers::anyone() && slot.retry.is_none_or(|at| at <= Instant::now()) {
        slot.link = Link::open().ok();
        slot.retry = slot.link.is_none().then(|| Instant::now() + RETRY);
    }
    Ok(panes)
}

/// The same, but nothing where it would take a new process.
pub(super) fn list_panes_if_open(format: &str) -> Option<String> {
    lock(&SLOT).link.as_mut()?.list_panes(format).ok()
}

pub fn close() {
    lock(&SLOT).link = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::fake::{self, Server};

    #[test]
    fn a_link_lists_what_a_new_client_lists_and_leaves_no_trace() {
        let Some(server) = Server::start("link") else { return };
        let run = |args: &[&str]| crate::tmux::run(args).unwrap();
        run(&["select-pane", "-t", "%0", "-T", "%end 1 | 한글 ' \""]);
        let format = super::super::PANE_FORMAT;
        let new_client = || run(&["list-panes", "-a", "-F", format]);
        let before = new_client();
        let mut link = Link::open().unwrap();
        assert_eq!(link.list_panes(format).unwrap(), before);
        run(&["new-session", "-d", "-s", "other", "sleep 600"]);
        run(&["split-window", "-t", "%0", "sleep 600"]);
        let after = link.list_panes(format).unwrap();
        assert_eq!(after, new_client(), "it sees what changed since");
        assert_eq!(after.lines().count(), 3);
        assert_eq!(
            run(&["display-message", "-p", "-t", "%0", "#{window_width}x#{window_height}"]),
            "120x40\n"
        );
        drop(link);
        assert_eq!(run(&["list-clients"]), "");
        drop(server);
    }

    #[test]
    fn a_link_ends_with_its_session_and_holds_none_that_should_end_when_left() {
        let Some(server) = Server::start("link-end") else {
            return;
        };
        let run = |args: &[&str]| crate::tmux::run(args).unwrap();
        let mut link = Link::open().unwrap();
        run(&["set-option", "-g", "destroy-unattached", "on"]);
        assert!(Link::open().is_err());
        run(&["set-option", "-g", "destroy-unattached", "off"]);
        run(&["new-session", "-d", "-s", "other", "sleep 600"]);
        run(&["kill-session", "-t", "work"]);
        assert!(link.list_panes("#{pane_id}").is_err());
        drop(server);
    }

    #[test]
    fn without_a_link_a_new_client_lists_the_panes() {
        fake::install(fake::Backend::Model(Box::new(fake::Fake::new())));
        assert!(list_panes("#{pane_id}").unwrap().starts_with("%0"));
        assert!(fake::with(|f| f.ran("list-panes")) > 0);
    }
}
