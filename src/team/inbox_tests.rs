use super::*;
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// A process that stands for an agent, or for a command that waits.
struct Program(Child);

impl Program {
    fn start() -> Self {
        Self(Command::new("/bin/sleep").arg("600").spawn().unwrap())
    }
    fn owner(&self) -> Owner {
        let pid = i32::try_from(self.0.id()).unwrap();
        let started = procs::bsd_info(pid).unwrap().start_secs;
        Owner { pid, started }
    }
    fn live(&self, conversation: &str) -> Live {
        Live {
            owner: self.owner(),
            agent: "claude".into(),
            conversation: (!conversation.is_empty()).then(|| conversation.into()),
            name: Some("engine".into()),
            project: Some("shop".into()),
        }
    }
    fn end(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.end();
    }
}

fn wait_as(inboxes: &Inboxes, owner: Owner, command: Owner, ms: Option<u64>) -> Receiver<Outcome> {
    let (tx, rx) = channel();
    let waiter = Waiter {
        owner,
        command,
        until: ms.map(|ms| Instant::now() + Duration::from_millis(ms)),
        reply: Box::new(move |outcome| tx.send(outcome).unwrap_or_default()),
    };
    inboxes.wait(waiter).unwrap();
    rx
}

/// What an immediate look finds, without saying it was printed.
fn look(inboxes: &Inboxes, agent: &Program) -> Option<(String, Receipt)> {
    let rx = wait_as(inboxes, agent.owner(), agent.owner(), Some(0));
    match rx.try_recv().unwrap() {
        Outcome::Messages(text, receipt) => Some((text, receipt)),
        Outcome::TimedOut => None,
    }
}

fn read(inboxes: &Inboxes, agent: &Program) -> String {
    let Some((text, receipt)) = look(inboxes, agent) else {
        return String::new();
    };
    assert!(inboxes.printed(&receipt));
    text
}

#[test]
fn what_came_first_is_read_first_and_only_once() {
    let (inboxes, agent) = (Inboxes::default(), Program::start());
    let live = agent.live("a");
    assert_eq!(read(&inboxes, &agent), "");
    for (from, text) in [("management@pro", "one"), ("research@lap", "tab\there")] {
        assert_eq!(inboxes.deliver(&live, from, text), Ok(false), "nobody waits");
    }
    assert_eq!(inboxes.badge(live.owner), (2, false));
    let (text, receipt) = look(&inboxes, &agent).unwrap();
    assert_eq!(text, "management@pro\tone\nresearch@lap\ttab\there\n");
    inboxes.deliver(&live, "late@m2", "three").unwrap();
    assert!(inboxes.printed(&receipt));
    assert_eq!(
        read(&inboxes, &agent),
        "late@m2\tthree\n",
        "what came while printing stays"
    );
    assert!(!inboxes.printed(&receipt));
    assert_eq!(read(&inboxes, &agent), "");
}

#[test]
fn a_failed_print_loses_nothing_and_neither_does_a_restart() {
    let (inboxes, agent) = (Inboxes::default(), Program::start());
    inboxes.deliver(&agent.live("a"), "x@m2", "kept").unwrap();
    assert!(look(&inboxes, &agent).is_some());
    let again = Inboxes::load();
    assert_eq!(read(&again, &agent), "x@m2\tkept\n");
    assert_eq!(
        read(&Inboxes::load(), &agent),
        "",
        "and what was read does not come back"
    );
}

#[test]
fn a_wait_ends_with_the_first_message_and_the_sender_learns_of_it() {
    let (inboxes, agent, command) = (Inboxes::default(), Program::start(), Program::start());
    let live = agent.live("a");
    let waiting = wait_as(&inboxes, live.owner, command.owner(), None);
    assert!(waiting.try_recv().is_err());
    assert_eq!(inboxes.badge(live.owner), (0, true));
    assert_eq!(inboxes.deliver(&live, "x@m2", "go"), Ok(true));
    assert!(matches!(waiting.try_recv().unwrap(), Outcome::Messages(text, _) if text == "x@m2\tgo\n"));
    assert_eq!(inboxes.deliver(&live, "x@m2", "more"), Ok(false), "it waits no more");
}

#[test]
fn a_killed_wait_counts_no_more_and_a_second_one_is_refused() {
    let (inboxes, agent, mut command) = (Inboxes::default(), Program::start(), Program::start());
    let live = agent.live("a");
    let waiting = wait_as(&inboxes, live.owner, command.owner(), None);
    let second = Waiter {
        owner: live.owner,
        command: agent.owner(),
        until: None,
        reply: Box::new(|_| {}),
    };
    assert!(inboxes.wait(second).is_err());
    let again = wait_as(&inboxes, live.owner, command.owner(), None);
    assert!(waiting.recv().is_err(), "the same command takes its own place");
    assert!(again.try_recv().is_err());
    command.end();
    assert_eq!(inboxes.badge(live.owner), (0, false));
    assert_eq!(inboxes.deliver(&live, "x@m2", "kept"), Ok(false));
    assert_eq!(read(&inboxes, &agent), "x@m2\tkept\n");
}

#[test]
fn time_runs_out_without_a_message_and_a_later_one_stays() {
    let (inboxes, agent, command) = (Arc::new(Inboxes::default()), Program::start(), Program::start());
    let keeper = Arc::clone(&inboxes);
    // It sleeps for good once there is nothing left to do.
    std::thread::spawn(move || keeper.until_next_look());
    let waiting = wait_as(&inboxes, agent.owner(), command.owner(), Some(30));
    let outcome = waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(matches!(outcome, Outcome::TimedOut));
    assert_eq!(inboxes.deliver(&agent.live("a"), "x@m2", "late"), Ok(false));
    assert_eq!(read(&inboxes, &agent), "x@m2\tlate\n");
}

#[test]
fn a_message_is_one_short_line_and_a_full_inbox_keeps_what_it_has() {
    let (inboxes, agent) = (Inboxes::default(), Program::start());
    let live = agent.live("a");
    for bad in ["", " \t", "two\nlines", "\u{1b}[31m", &"가".repeat(MAX_TEXT / 3 + 1)] {
        assert!(inboxes.deliver(&live, "x@m2", bad).is_err(), "{bad:?}");
    }
    let long = "가".repeat(MAX_TEXT / 3);
    let sent = (0..100)
        .take_while(|_| inboxes.deliver(&live, "x@m2", &long).is_ok())
        .count();
    let line = long.len() + "x@m2\t\n".len();
    assert_eq!(sent, MAX_INBOX / line);
    assert_eq!(read(&inboxes, &agent).len(), sent * line);
}

#[test]
fn a_new_conversation_keeps_the_inbox_and_only_the_last_one_passes_it_on() {
    let (inboxes, mut agent, resumed) = (Inboxes::default(), Program::start(), Program::start());
    inboxes.deliver(&agent.live("a"), "x@m2", "for you").unwrap();
    inboxes.reconcile(&[agent.live("")]);
    inboxes.reconcile(&[agent.live("b")]);
    assert_eq!(inboxes.badge(agent.owner()).0, 1);
    agent.end();
    inboxes.reconcile(&[resumed.live("a")]);
    assert_eq!(inboxes.held()[0]["count"], 1);
    assert_eq!(read(&inboxes, &resumed), "", "a is not the last conversation");
    inboxes.reconcile(&[resumed.live("b")]);
    assert!(inboxes.held().is_empty());
    assert_eq!(read(&inboxes, &resumed), "x@m2\tfor you\n");
}

#[test]
fn a_conversation_in_which_nothing_was_said_does_not_count() {
    let (inboxes, mut agent, resumed) = (Inboxes::default(), Program::start(), Program::start());
    inboxes.deliver(&agent.live("a"), "x@m2", "for you").unwrap();
    inboxes.reconcile(&[agent.live("")]);
    agent.end();
    inboxes.reconcile(&[resumed.live("a")]);
    assert_eq!(read(&inboxes, &resumed), "x@m2\tfor you\n");
}

#[test]
fn an_inbox_has_one_owner_and_waits_while_it_is_unclear_who() {
    let (inboxes, mut agent) = (Inboxes::default(), Program::start());
    let (one, two) = (Program::start(), Program::start());
    inboxes.deliver(&agent.live("a"), "x@m2", "for you").unwrap();
    let (_, old) = look(&inboxes, &agent).unwrap();
    agent.end();
    inboxes.reconcile(&[one.live("a"), two.live("a")]);
    assert_eq!(inboxes.held().len(), 1);
    // One that has messages of its own keeps those apart.
    inboxes.deliver(&one.live("c"), "y@m2", "own").unwrap();
    inboxes.reconcile(&[one.live("a")]);
    assert_eq!(inboxes.held().len(), 1);
    assert_eq!(read(&inboxes, &one), "y@m2\town\n");
    inboxes.reconcile(&[one.live("a")]);
    assert!(!inboxes.printed(&old), "a former owner reads nothing away");
    assert_eq!(read(&inboxes, &one), "x@m2\tfor you\n");
}

#[test]
fn what_nobody_comes_back_for_is_kept_for_thirty_days() {
    let (inboxes, mut agent, other) = (Inboxes::default(), Program::start(), Program::start());
    inboxes.deliver(&agent.live("a"), "x@m2", "old").unwrap();
    inboxes.deliver(&other.live("b"), "x@m2", "in use").unwrap();
    let start = crate::now_ms();
    agent.end();
    let count = |now: u64| {
        lock(&inboxes.state).reconcile(&[], now);
        lock(&inboxes.state).inboxes.len()
    };
    assert_eq!((count(start), count(start + KEPT_MS - 1)), (2, 2));
    assert_eq!(count(start + KEPT_MS), 1);
    assert_eq!(count(start + 10 * KEPT_MS), 1, "an agent that lives keeps its own");
    assert_eq!(read(&Inboxes::load(), &other), "x@m2\tin use\n");
}
