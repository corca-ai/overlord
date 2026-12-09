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

#[test]
fn only_a_claude_session_busy_for_a_while_is_looked_at_and_not_on_every_scan() {
    let (mut tracker, now) = (Tracker::default(), crate::now_ms());
    let mut looks = 0;
    let mut scan = |tracker: &mut Tracker, pane: (i32, Agent), state: &mut Option<State>, screen: &str| {
        let mut pending = 0;
        tracker.complete_from_screen(pane, state, &mut pending, || {
            looks += 1;
            Some(screen.to_string())
        });
        (state.as_ref().map(|s| (s.kind, s.source)), pending, looks)
    };
    let claude = (7, Agent::Claude);
    // Busy for a while, with the dialog up: the pane needs its user, and says why it knows.
    let mut state = busy(now - 60_000, "claude_session");
    let seen = scan(&mut tracker, claude, &mut state, FORWARDED_COMMAND);
    assert_eq!(seen, (Some(("needs_you", "claude_screen")), 1, 1));
    // The next scan reuses that look instead of capturing again.
    let mut state = busy(now - 60_000, "claude_session");
    let seen = scan(&mut tracker, claude, &mut state, WORKING);
    assert_eq!(seen, (Some(("needs_you", "claude_screen")), 1, 1));
    // Never looked at: a turn that just began, another agent, a state from another source, no state.
    for (pane, mut state) in [
        ((8, Agent::Claude), busy(now - 1_000, "claude_session")),
        ((9, Agent::Codex), busy(now - 60_000, "codex_rollout")),
        ((10, Agent::Claude), busy(now - 60_000, "claude_transcript")),
        ((11, Agent::Claude), None),
    ] {
        let seen = scan(&mut tracker, pane, &mut state, FORWARDED_COMMAND);
        assert_eq!((seen.1, seen.2), (0, 1), "{pane:?}");
        assert_ne!(seen.0.map(|s| s.0), Some("needs_you"), "{pane:?}");
    }
    // A working screen leaves the state alone.
    let mut state = busy(now - 60_000, "claude_session");
    let seen = scan(&mut tracker, (12, Agent::Claude), &mut state, WORKING);
    assert_eq!(seen, (Some(("working", "claude_session")), 0, 2));
}
