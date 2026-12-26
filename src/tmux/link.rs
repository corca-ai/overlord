//! One tmux client that stays to list the panes, read them and type into them. Starting a
//! tmux process each time costs several times as much CPU as all the rest of a look or a key.
//! It attaches in control mode, like the live view, without a size, without output, and only
//! while somebody looks.

use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use crate::fs_util::lock;

/// tmux answers within a millisecond; one that does not is asked through a new process.
const PATIENCE: Duration = Duration::from_secs(1);
/// What must not be sent again is waited for longer.
const WRITE_PATIENCE: Duration = Duration::from_secs(5);
/// How long to do without the link after it broke, such as when its session was closed.
const RETRY: Duration = Duration::from_secs(20);

/// The frequent commands. Each names its target, so it does the same whoever sends it. What
/// arranges windows is rare and may end the very session the link is attached to.
const READS: [&str; 5] = [
    "display-message",
    "capture-pane",
    "list-panes",
    "list-clients",
    "show-options",
];
/// These must not run twice.
const WRITES: [&str; 2] = ["send-keys", "paste-buffer"];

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

/// As tmux's own parser reads it: nothing is special between single quotes.
fn command_line(args: &[&str]) -> String {
    let quoted: Vec<_> = args.iter().map(|a| format!("'{}'", a.replace('\'', r"'\''"))).collect();
    quoted.join(" ") + "\n"
}

/// Whether a block, named by what follows its `%begin`, answers a command this client sent.
/// The commands of the user's hooks answer here as well, without the flag at the end.
pub(crate) fn answers_us(id: &str) -> bool {
    id.ends_with(" 1")
}

/// Passes on what each command answers. Everything between the answers is notifications.
fn read_answers(output: ChildStdout, answers: &Sender<Answer>) {
    let mut output = BufReader::new(output);
    let mut attached = false;
    let mut pass = |id: &str, answer: Answer| {
        let expected = !attached || answers_us(id);
        attached = true;
        !expected || answers.send(answer).is_ok()
    };
    let mut block: Option<(String, String)> = None;
    let mut line = Vec::new();
    while output.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let text = String::from_utf8_lossy(&line);
        let text = text.strip_suffix('\n').unwrap_or(&text);
        block = match block.take() {
            None => text.strip_prefix("%begin ").map(|id| (id.to_string(), String::new())),
            Some((id, body)) if text.strip_prefix("%end ") == Some(id.as_str()) => {
                if !pass(&id, Ok(body)) {
                    return;
                }
                None
            }
            Some((id, body)) if text.strip_prefix("%error ") == Some(id.as_str()) => {
                if !pass(&id, Err(body.trim().to_string())) {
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
        let chosen = super::run_new(&["display-message", "-p", "#{session_id} #{destroy-unattached}"]);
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
        link.answer(PATIENCE)?.map_err(io::Error::other)?;
        Ok(link)
    }

    fn answer(&self, patience: Duration) -> io::Result<Answer> {
        self.answers.recv_timeout(patience).map_err(io::Error::other)
    }

    fn send(&mut self, line: &str) -> io::Result<()> {
        // An ended client has closed its output, which its reader notices.
        if matches!(self.answers.try_recv(), Err(TryRecvError::Disconnected)) {
            return Err(io::Error::other("tmux client ended"));
        }
        self.input.write_all(line.as_bytes())?;
        self.input.flush()
    }

    fn list_panes(&mut self, format: &str) -> io::Result<String> {
        self.send(&command_line(&["list-panes", "-a", "-F", format]))?;
        self.answer(PATIENCE)?.map_err(io::Error::other)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Slot {
    /// A link that failed once is given up: its late answer would pass for the next one.
    fn broken(&mut self) {
        self.link = None;
        self.retry = Some(Instant::now() + RETRY);
    }

    fn list_panes(&mut self, format: &str) -> Option<String> {
        let panes = self.link.as_mut()?.list_panes(format);
        if panes.is_err() {
            self.broken();
        }
        panes.ok()
    }
}

/// Whether the link does the same with these as a new process. A line break would end the
/// command, and only a process takes a `;` at the end of an argument for the next command.
fn may_run(args: &[&str]) -> bool {
    args.first().is_some_and(|c| READS.contains(c) || WRITES.contains(c))
        && !args.iter().any(|a| a.contains('\n') || a.ends_with(';'))
}

/// What tmux answers, or nothing where a new process has to ask it.
pub(super) fn run(args: &[&str]) -> Option<Answer> {
    if !may_run(args) {
        return None;
    }
    let writes = WRITES.contains(args.first()?);
    let mut slot = lock(&SLOT);
    let link = slot.link.as_mut()?;
    let sent = link.send(&command_line(args)).is_ok();
    if sent && let Ok(answer) = link.answer(if writes { WRITE_PATIENCE } else { PATIENCE }) {
        return Some(answer);
    }
    slot.broken();
    // It may have arrived, and a key must not be pressed twice.
    (writes && sent).then(|| Err(super::NO_ANSWER.into()))
}

/// Lists the panes, through the link if there is one.
pub(super) fn list_panes(format: &str) -> Result<String, String> {
    if let Some(panes) = list_panes_if_open(format) {
        return Ok(panes);
    }
    // Nobody waits for the link while a new process asks.
    let panes = super::run_new(&["list-panes", "-a", "-F", format])?;
    let mut slot = lock(&SLOT);
    // Only now is there certainly a server: attaching would start one.
    if slot.link.is_none() && crate::lookers::anyone() && slot.retry.is_none_or(|at| at <= Instant::now()) {
        slot.link = Link::open().ok();
        slot.retry = slot.link.is_none().then(|| Instant::now() + RETRY);
    }
    Ok(panes)
}

/// The same, but nothing where it would take a new process.
pub(super) fn list_panes_if_open(format: &str) -> Option<String> {
    lock(&SLOT).list_panes(format)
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
        let mut link = Link::open().unwrap();
        // A new pane has no directory until its program starts, maybe between two looks.
        let mut agreed = |panes: usize| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                let listed = link.list_panes(format).unwrap();
                listed.lines().count() == panes && listed == new_client()
            })
        };
        assert!(agreed(1), "it lists the same");
        run(&["new-session", "-d", "-s", "other", "sleep 600"]);
        run(&["split-window", "-t", "%0", "sleep 600"]);
        assert!(agreed(3), "it sees what changed since");
        assert_eq!(
            run(&["display-message", "-p", "-t", "%0", "#{window_width}x#{window_height}"]),
            "120x40\n"
        );
        drop(link);
        assert_eq!(run(&["list-clients"]), "");
        drop(server);
    }

    /// Asks through a link and through a new client, which have to agree.
    fn both(link: &mut Link, args: &[&str]) -> Answer {
        link.send(&command_line(args)).unwrap();
        let answer = link.answer(PATIENCE).unwrap();
        assert_eq!(answer, crate::tmux::run_new(args), "{args:?}");
        answer
    }

    /// A server with the pane `%1` in a session the link is not attached to.
    fn beside(test: &str, program: &str) -> Option<(Server, Link)> {
        let server = Server::start(test)?;
        let link = Link::open().unwrap();
        let start = ["new-session", "-d", "-s", "other", "-x", "40", "-y", "9", program];
        crate::tmux::run_new(&start).unwrap();
        Some((server, link))
    }

    #[test]
    fn only_what_means_the_same_goes_through_a_link() {
        assert!(may_run(&["send-keys", "-H", "-t", "%1", "3b"]));
        assert!(may_run(&["capture-pane", "-p", "-t", "%1"]));
        assert!(!may_run(&["kill-pane", "-t", "%1"]));
        assert!(!may_run(&["send-keys", "-t", "%1", "a\nkill-server"]));
        assert!(!may_run(&["send-keys", "-t", "%1", ";"]));
        assert!(!may_run(&[]));
    }

    #[test]
    fn a_link_answers_as_a_new_client_does() {
        let Some((server, mut link)) = beside("link-same", "sleep 600") else {
            return;
        };
        let odd = "it's \"#{pane_id}\" ; $HOME ~ {a} \\ 한글";
        for args in [
            &["display-message", "-p", "-t", "%1", crate::tmux::SCREEN_FORMAT][..],
            &["display-message", "-p", "-t", "%1", "#{pane_mode}"],
            &["display-message", "-p", "-t", "%1", odd],
            &["show-options", "-wqv", "-t", "%1", "window-size"],
            &["capture-pane", "-p", "-t", "%1"],
            &["capture-pane", "-p", "-t", "%99"],
            &["send-keys", "-t", "%99", "Up"],
        ] {
            let _ = both(&mut link, args);
        }
        drop(server);
    }

    #[test]
    fn the_hooks_of_the_user_do_not_shift_the_answers() {
        let Some((server, mut link)) = beside("link-hooks", "sleep 600") else {
            return;
        };
        let hook = ["set-hook", "-g", "after-capture-pane", "display-message -p hooked"];
        crate::tmux::run_new(&hook).unwrap();
        for _ in 0..3 {
            link.send(&command_line(&["capture-pane", "-p", "-t", "%1"])).unwrap();
            assert!(!link.answer(PATIENCE).unwrap().unwrap().contains("hooked"));
            link.send(&command_line(&["display-message", "-p", "-t", "%1", "#{pane_id}"]))
                .unwrap();
            assert_eq!(link.answer(PATIENCE).unwrap(), Ok("%1\n".into()));
        }
        drop(server);
    }

    #[test]
    fn a_link_types_and_scrolls_as_a_new_client_does() {
        let Some((server, mut link)) = beside("link-keys", "seq 50; exec cat") else {
            return;
        };
        let new_client = |args: &[&str]| crate::tmux::run_new(args).unwrap();
        let screen = || new_client(&["capture-pane", "-p", "-t", "%1"]);
        let soon = |text: &str| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                screen().contains(text)
            })
        };
        assert!(soon("50"), "the program runs");
        both(&mut link, &["send-keys", "-H", "-t", "%1", "27", "c3", "a9"]).unwrap();
        assert!(soon("'é'é"), "both clients typed");
        // The keys of a mode are found through the client that sends them.
        new_client(&["copy-mode", "-t", "%1"]);
        both(&mut link, &["send-keys", "-X", "-N", "2", "-t", "%1", "scroll-up"]).unwrap();
        let place = ["display-message", "-p", "-t", "%1", "#{pane_mode} #{scroll_position}"];
        assert_eq!(both(&mut link, &place).unwrap(), "copy-mode 4\n");
        both(&mut link, &["send-keys", "-t", "%1", "PPage"]).unwrap();
        assert_ne!(both(&mut link, &place).unwrap(), "copy-mode 4\n");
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

    #[test]
    fn a_pane_is_listed_whatever_its_directory_is_called() {
        let Some(_server) = Server::start("paths") else { return };
        let odd = std::env::temp_dir().join(format!("overlord tab\tand\nline {}", std::process::id()));
        std::fs::create_dir_all(&odd).unwrap();
        let odd = odd.canonicalize().unwrap();
        crate::tmux::run(&["new-window", "-c", odd.to_str().unwrap(), "sleep 600"]).unwrap();
        let mut link = Link::open().unwrap();
        let found = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            let listed = link.list_panes(super::super::PANE_FORMAT).unwrap();
            let (panes, _) = super::super::parse_panes(&listed);
            panes.len() == 2 && panes.iter().any(|p| std::path::Path::new(&p.path) == odd)
        });
        std::fs::remove_dir_all(&odd).unwrap();
        assert!(found, "both panes, with their directories");
    }
}
