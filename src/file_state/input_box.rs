//! Whether an agent's input box is clear, read from the pane's screen. Each agent
//! draws its own input row, so what a screen means is decided here, per agent.

use crate::procs::Agent;
use crate::tmux::Screen;

/// The marker that begins the agent's input row and the gap that follows it, for the
/// agents whose input row is known.
fn prompt(agent: Agent) -> Option<(char, char)> {
    match agent {
        Agent::Claude => Some(('❯', '\u{a0}')),
        Agent::Codex => Some(('›', ' ')),
        Agent::Agy | Agent::Pi => None,
    }
}

fn apply_sgr(params: &str, dim: &mut bool) {
    let mut it = params.split(';');
    while let Some(param) = it.next() {
        match param {
            "" | "0" | "22" => *dim = false,
            "2" => *dim = true,
            // An extended colour carries its own numbers: `38;5;n` or `38;2;r;g;b`.
            "38" | "48" | "58" => match it.next() {
                Some("5") => drop(it.next()),
                Some("2") => drop(it.nth(2)),
                _ => {}
            },
            _ => {}
        }
    }
}

fn skip_escape(chars: &mut std::str::Chars<'_>, dim: &mut bool) {
    match chars.next() {
        Some('[') => {
            let mut params = String::new();
            for c in chars.by_ref() {
                if ('\x40'..='\x7e').contains(&c) {
                    if c == 'm' {
                        apply_sgr(&params, dim);
                    }
                    return;
                }
                params.push(c);
            }
        }
        // A hyperlink ends with BEL or `ESC \`.
        Some(']') => {
            let mut prev = ' ';
            for c in chars.by_ref() {
                if c == '\x07' || (prev == '\x1b' && c == '\\') {
                    return;
                }
                prev = c;
            }
        }
        _ => {}
    }
}

/// The characters of row `y` of an ANSI capture, each with whether it is drawn dim.
/// The attributes of a row continue from the rows above it.
fn row_cells(text: &str, y: u32) -> Vec<(char, bool)> {
    let (mut dim, mut row, mut cells) = (false, 0, Vec::new());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\n' if row == y => break,
            '\n' => row += 1,
            '\x1b' => skip_escape(&mut chars, &mut dim),
            c if row == y => cells.push((c, dim)),
            _ => {}
        }
    }
    cells
}

/// Whether `agent`'s input is clear on `screen`, an ANSI capture of its pane: the cursor
/// rests right after the prompt marker that begins its row, with nothing behind it but a
/// dim placeholder. Anything else is not clear: text typed there joins an unsent draft
/// or goes to a menu or a dialog. `None` when the agent's input row is not known.
pub(crate) fn input_clear(agent: Agent, screen: &Screen) -> Option<bool> {
    let prompt = prompt(agent)?;
    let cells = row_cells(&screen.text, screen.cursor.y);
    let [(marker, _), (gap, _), rest @ ..] = cells.as_slice() else {
        return Some(false);
    };
    Some((*marker, *gap) == prompt && screen.cursor.x == 2 && rest.iter().all(|(c, dim)| *dim || c.is_whitespace()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::Cursor;

    fn screen(rows: &[&str], x: u32, y: u32) -> Screen {
        Screen {
            cursor: Cursor { x, y, visible: true },
            text: rows.join("\n"),
            width: 80,
            height: rows.len() as u32,
            mouse: false,
            mode: String::new(),
        }
    }

    const RULE: &str = "\x1b[37m────────\x1b[39m";
    const CODEX_EMPTY: &str =
        "\x1b[1m›\x1b[0m\x1b[39m\x1b[49m \x1b[2mAsk Codex to do anything\x1b[0m\x1b[39m\x1b[49m   ";
    const CLAUDE_EMPTY: &str = "\x1b[39m❯\u{a0}\x1b[2mTry \"how do I log an error?\"\x1b[0m\x1b[39m\x1b[49m   ";

    #[test]
    fn an_input_box_with_only_a_placeholder_is_clear() {
        let codex = |rows: &[&str], x, y| input_clear(Agent::Codex, &screen(rows, x, y));
        let claude = |rows: &[&str], x, y| input_clear(Agent::Claude, &screen(rows, x, y));
        assert_eq!(codex(&["• Done.", "", CODEX_EMPTY, ""], 2, 2), Some(true));
        assert_eq!(claude(&[RULE, CLAUDE_EMPTY, RULE], 2, 1), Some(true));
        assert_eq!(claude(&[RULE, "❯\u{a0}      ", RULE], 2, 1), Some(true));
        // The placeholder's dimness was set on the row above; a colour number is not dimness.
        assert_eq!(codex(&["\x1b[38;5;2mok\x1b[0m\x1b[2m", "› hint"], 2, 1), Some(true));
        // Another agent's prompt is not this agent's input row.
        assert_eq!(codex(&[RULE, CLAUDE_EMPTY, RULE], 2, 1), Some(false));
        assert_eq!(claude(&["", CODEX_EMPTY, ""], 2, 1), Some(false));
    }

    #[test]
    fn a_draft_or_another_cursor_row_is_not_a_clear_input() {
        let codex = |rows: &[&str], x, y| input_clear(Agent::Codex, &screen(rows, x, y));
        let claude = |rows: &[&str], x, y| input_clear(Agent::Claude, &screen(rows, x, y));
        let codex_draft = "\x1b[1m›\x1b[0m\x1b[39m\x1b[49m HUMAN-DRAFT      ";
        let claude_draft = "\x1b[39m❯\u{a0}HUMAN-DRAFT      ";
        for x in [13, 2] {
            // The cursor at the end of the draft, or moved back to its start.
            assert_eq!(codex(&["", codex_draft, ""], x, 1), Some(false), "codex {x}");
            assert_eq!(claude(&[RULE, claude_draft, RULE], x, 1), Some(false), "claude {x}");
        }
        // The cursor is elsewhere: a menu, a dialog, a shell prompt, an empty row.
        assert_eq!(codex(&[CODEX_EMPTY, "  Press enter to confirm"], 24, 1), Some(false));
        assert_eq!(codex(&["› 1. Yes, proceed (y)", "  2. No"], 2, 0), Some(false));
        assert_eq!(codex(&["\x1b[38;5;2m$ \x1b[0mls"], 2, 0), Some(false));
        assert_eq!(claude(&["! \x1b[2mbash mode\x1b[0m"], 2, 0), Some(false));
        assert_eq!(claude(&[CLAUDE_EMPTY, ""], 0, 1), Some(false));
        // A colour number 2 after `38;5` does not make plain text a placeholder.
        assert_eq!(codex(&["› \x1b[38;5;2mgreen draft\x1b[0m"], 2, 0), Some(false));
    }

    #[test]
    fn an_agent_whose_input_row_is_not_known_reports_nothing() {
        for agent in [Agent::Agy, Agent::Pi] {
            assert_eq!(input_clear(agent, &screen(&["", CODEX_EMPTY, ""], 2, 1)), None);
        }
    }
}
