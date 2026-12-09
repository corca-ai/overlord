use crate::file_state::dialog::claude_prompt;
use crate::file_state::{State, Tracker};
use crate::procs::Agent;

/// Captured from Claude Code 2.1: a Bash command a teammate agent asked to run.
const FORWARDED_COMMAND: &str = "
● The probe subagent is running in the background with that
  single command. I'll report its output when it finishes.

─────────────────────────────────────────────────────────────────
 Bash command · from the probe agent
 Create probe file and print done

╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 touch sub-probe.txt && echo done
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
 ❯ 1. Yes
   2. Yes, and always allow access to /srv/project from
      this project
   3. Yes, and switch to auto mode · auto mode handles these
      prompts for you
   4. No

 Tab to amend · Esc to cancel
";

/// The same dialog for the session's own command, with the selection moved to `No`.
const OWN_COMMAND: &str = "
  ⎿  $ touch probe.txt

─────────────────────────────────────────────────────────────────
 Bash command
 Create empty probe.txt file

╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 touch probe.txt
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
   1. Yes
   2. Yes, and always allow access to /srv/project from
      this project
 ❯ 3. No

 Tab to amend · Esc to cancel
";

const FILE_EDIT: &str = "
─────────────────────────────────────────────────────────────────
 Create file
 hello.txt
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
  1 hello
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 Do you want to create hello.txt?
 ❯ 1. Yes
   2. Yes, and switch to accept edits (auto-approve file edits
      and common file commands) for this session (shift+tab)
   3. No

 Tab to amend · Esc to cancel
";

/// A working session with no dialog: its answer lists choices, and the input box
/// below holds a draft that begins like one.
const WORKING: &str = "
● Which do you want?
  1. Yes
  2. No

✻ Thinking… (12s · esc to interrupt)

─────────────────────────────────────────────────────────────────
❯\u{a0}1. Yes, the first one
─────────────────────────────────────────────────────────────────
  ⏵⏵ bypass permissions on (shift+tab to cycle)
";

#[test]
fn a_claude_menu_with_a_question_and_a_selected_choice_waits_for_the_user() {
    for (name, screen) in [
        ("forwarded", FORWARDED_COMMAND),
        ("own", OWN_COMMAND),
        ("edit", FILE_EDIT),
    ] {
        assert!(claude_prompt(screen), "{name}");
    }
    assert!(!claude_prompt(WORKING));
    assert!(!claude_prompt(""));
    // The marker on a choice without a question above it is a list, not a dialog.
    assert!(!claude_prompt(" Pick one of\n ❯ 1. Yes\n   2. No\n"));
    // The input box below means the dialog is text the agent is printing, whether it holds a draft or not.
    for input in ["❯\u{a0}", "❯\u{a0}a draft"] {
        assert!(
            !claude_prompt(&format!("{FORWARDED_COMMAND}────\n{input}\n────\n")),
            "{input}"
        );
    }
    // Numbers far above the question are not its choices.
    let above = format!("1. Read\n{}Go on?\n ❯ 2. No\n", "text\n".repeat(14));
    assert!(!claude_prompt(&above));
    // A dialog that has scrolled far up the conversation is not the one on screen now.
    let scrolled = format!("{FORWARDED_COMMAND}{}", "● more output\n".repeat(30));
    assert!(!claude_prompt(&scrolled));
}

fn busy(since: u64, source: &'static str) -> Option<State> {
    Some(State {
        kind: "working",
        since,
        approx: false,
        source,
        session_id: Some("s-1".into()),
    })
}

type Seen = (Option<(&'static str, &'static str)>, usize, usize);

/// One scan of a pane whose screen shows `screen`; also counts how often it is captured.
#[derive(Default)]
struct Pane(Tracker, usize);

impl Pane {
    fn scan(&mut self, pane: (i32, Agent, u64), mut state: Option<State>, screen: Option<&str>) -> Seen {
        let mut pending = 0;
        self.0.complete_from_screen(pane, &mut state, &mut pending, || {
            self.1 += 1;
            screen.map(String::from)
        });
        (state.map(|s| (s.kind, s.source)), pending, self.1)
    }
}

const NOW: u64 = 100_000;
const LOOKING: Option<(&str, &str)> = Some(("working", "claude_session"));
const WAITING: Option<(&str, &str)> = Some(("needs_you", "claude_screen"));

#[test]
fn a_dialog_is_looked_for_at_intervals_until_a_look_finds_it_gone() {
    let mut pane = Pane::default();
    let mut scan = |after: u64, screen: Option<&str>| {
        let state = busy(NOW - 60_000, "claude_session");
        pane.scan((7, Agent::Claude, NOW + after), state, screen)
    };
    assert_eq!(scan(0, Some(FORWARDED_COMMAND)), (WAITING, 1, 1));
    assert_eq!(
        scan(4_999, Some(WORKING)),
        (WAITING, 1, 1),
        "the last look still counts"
    );
    assert_eq!(scan(5_000, None), (WAITING, 1, 2), "a failed capture says nothing new");
    assert_eq!(
        scan(6_000, Some(WORKING)),
        (WAITING, 1, 2),
        "nor is it repeated at once"
    );
    assert_eq!(scan(10_000, Some(WORKING)), (LOOKING, 0, 3), "answered");
    assert_eq!(scan(15_000, Some(OWN_COMMAND)), (WAITING, 1, 4));
    // The turn ended; the next one starts without what was seen in it.
    let ended = pane.scan((7, Agent::Claude, NOW + 15_001), None, None);
    assert_eq!(ended, (None, 0, 4));
    let next = busy(NOW, "claude_session");
    assert_eq!(pane.scan((7, Agent::Claude, NOW + 15_002), next, None), (LOOKING, 0, 5));
}

#[test]
fn only_a_claude_session_busy_for_a_while_is_looked_at() {
    let mut pane = Pane::default();
    for (agent, state) in [
        (Agent::Claude, busy(NOW - 1_000, "claude_session")),
        (Agent::Codex, busy(NOW - 60_000, "codex_rollout")),
        (Agent::Claude, busy(NOW - 60_000, "claude_transcript")),
        (Agent::Claude, None),
    ] {
        let seen = pane.scan((8, agent, NOW), state, Some(FORWARDED_COMMAND));
        assert_ne!(seen.0, WAITING);
        assert_eq!((seen.1, seen.2), (0, 0));
    }
    // The turn is over for the session, but not for the teammate whose command waits.
    let ended = busy(NOW - 60_000, "claude_turn_ended").map(|s| State { kind: "idle", ..s });
    let seen = pane.scan((8, Agent::Claude, NOW), ended, Some(FORWARDED_COMMAND));
    assert_eq!(seen, (WAITING, 1, 1));
}
