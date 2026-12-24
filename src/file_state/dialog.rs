//! A dialog on the agent's screen that waits for the user while the agent's own
//! state file still says it is working: Claude Code keeps its session status busy
//! for some permission prompts (seen with a command forwarded from a teammate agent).
//! Only the screen tells, so it is read rarely and only where it can matter.

use super::State;
use super::tracker::Tracker;
use crate::procs::Agent;

/// A turn younger than this is not looked at: most turns end sooner, and a prompt
/// nobody has seen for a few seconds is not yet a missed one.
const BUSY_FOR: u64 = 5_000;
/// A pane that is looked at is looked at again no sooner than this, so a long turn
/// costs one capture per interval instead of one per scan.
const LOOK_EVERY: u64 = 5_000;
/// The dialog is drawn at the bottom of the screen, below the conversation.
const BOTTOM_ROWS: usize = 24;
/// A question stands at most this many rows above the choice the marker is on.
const QUESTION_ABOVE: usize = 12;

/// Whether this pane's screen can say more than its state: a Claude Code session whose
/// own status has been busy for a while.
fn worth_a_look(agent: Agent, state: &State, now: u64) -> bool {
    agent == Agent::Claude
        && matches!(
            (state.kind, state.source),
            ("working", "claude_session") | ("idle", "claude_turn_ended")
        )
        && now.saturating_sub(state.since) >= BUSY_FOR
}

/// `❯ 2. No`: the selection marker on a numbered choice, as Claude Code draws its menus.
/// The input box draws the same marker followed by a no-break space, which is no match.
fn selected_choice(row: &str) -> bool {
    row.trim_start().strip_prefix("❯ ").is_some_and(numbered)
}

fn numbered(row: &str) -> bool {
    let digits = row.bytes().take_while(u8::is_ascii_digit).count();
    (1..=2).contains(&digits) && row[digits..].starts_with(". ")
}

/// The input box, which a dialog takes the place of. An empty one ends at its marker.
fn input_box(row: &str) -> bool {
    let row = row.trim_start();
    row == "❯" || row.starts_with("❯\u{a0}")
}

/// Whether the bottom of a plain capture of a Claude Code pane shows a menu that waits
/// for an answer: a question, then numbered choices with the selection marker on one.
pub(super) fn claude_prompt(screen: &str) -> bool {
    let rows: Vec<&str> = screen
        .lines()
        .map(str::trim_end)
        .filter(|row| !row.is_empty())
        .collect();
    let bottom = &rows[rows.len().saturating_sub(BOTTOM_ROWS)..];
    let Some(at) = bottom.iter().rposition(|row| selected_choice(row)) else {
        return false;
    };
    if bottom[at + 1..].iter().any(|row| input_box(row)) {
        return false;
    }
    let from = at.saturating_sub(QUESTION_ABOVE);
    let asked = bottom[from..at].iter().any(|row| row.ends_with('?'));
    asked && bottom[from..].iter().any(|row| numbered(row.trim_start()))
}

impl Tracker {
    /// Lets the screen correct an observation the agent's files cannot: a pane whose
    /// adapter asks for it is captured (`capture`) at most once per `LOOK_EVERY`, and
    /// a dialog found there makes the agent wait for the user.
    pub fn complete_from_screen(
        &mut self,
        (pid, agent, now): (i32, Agent, u64),
        state: &mut Option<State>,
        pending_questions: &mut usize,
        capture: impl FnOnce() -> Option<String>,
    ) {
        let Some(state) = state.as_mut().filter(|s| worth_a_look(agent, s, now)) else {
            self.dialogs.remove(&pid);
            return;
        };
        let last = self.dialogs.get(&pid).copied();
        let waiting = match last {
            Some((at, waiting)) if now.saturating_sub(at) < LOOK_EVERY => waiting,
            _ => {
                // A capture that fails says nothing new: a dialog seen before is still there.
                let before = last.is_some_and(|(_, waiting)| waiting);
                let waiting = capture().map_or(before, |screen| claude_prompt(&screen));
                self.dialogs.insert(pid, (now, waiting));
                waiting
            }
        };
        if waiting {
            state.kind = "needs_you";
            state.source = "claude_screen";
            *pending_questions = (*pending_questions).max(1);
        }
    }
}
