//! One screen on its way to a viewer: whole, or as the lines that changed since the last.
//!
//! The stream is compressed over a window of 32 KiB. The screen of a large terminal is longer
//! than that with its colors, so what is repeated of it is sent anew with every frame, unless
//! it is left out here.

use crate::tmux;

#[derive(PartialEq, Eq, serde::Serialize)]
pub(super) struct Look {
    pub width: u32,
    pub height: u32,
    pub mouse: bool,
    pub mode: String,
    pub cursor: tmux::Cursor,
}

#[derive(PartialEq, Eq)]
pub(super) struct Frame {
    pub text: String,
    pub look: Look,
}

#[derive(serde::Serialize)]
pub(super) struct ScreenEvent<'a> {
    pane: &'a str,
    #[serde(flatten)]
    look: &'a Look,
    ansi: bool,
    #[serde(flatten)]
    body: Body<'a>,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum Body<'a> {
    Whole {
        text: &'a str,
    },
    /// These lines, between so many of the last screen's first and last ones.
    Changed {
        head: usize,
        tail: usize,
        lines: Vec<&'a str>,
    },
}

impl<'a> ScreenEvent<'a> {
    /// `last` is the frame the viewer has, if it can put a changed one together.
    pub(super) fn new(pane: &'a str, frame: &'a Frame, last: Option<&Frame>) -> Self {
        let last = last.filter(|l| (l.look.width, l.look.height) == (frame.look.width, frame.look.height));
        Self {
            pane,
            look: &frame.look,
            ansi: true,
            body: last.map_or(Body::Whole { text: &frame.text }, |l| {
                let (head, tail, lines) = changed(&l.text, &frame.text);
                Body::Changed { head, tail, lines }
            }),
        }
    }
}

/// How many lines at the top and at the bottom are the same in both, and those of `now` between.
fn changed<'a>(was: &str, now: &'a str) -> (usize, usize, Vec<&'a str>) {
    let was: Vec<&str> = was.split('\n').collect();
    let mut lines: Vec<&str> = now.split('\n').collect();
    let head = was.iter().zip(&lines).take_while(|(a, b)| a == b).count();
    let below = was[head..].iter().rev().zip(lines[head..].iter().rev());
    let tail = below.take_while(|(a, b)| a == b).count();
    lines.truncate(lines.len() - tail);
    lines.drain(..head);
    (head, tail, lines)
}

#[cfg(test)]
mod tests {
    use super::changed;

    /// What the page does with it.
    fn put_together(was: &str, (head, tail, lines): (usize, usize, Vec<&str>)) -> String {
        let was: Vec<&str> = was.split('\n').collect();
        [&was[..head], &lines[..], &was[was.len() - tail..]].concat().join("\n")
    }

    #[test]
    fn a_changed_screen_is_the_last_one_with_other_lines_in_it() {
        let screens = [
            "", "a", "a\nb\nc", "a\nx\nc", "a\nc", "a\na\na", "a\na", "\n\n", "c\nb\na",
        ];
        for was in screens {
            for now in screens {
                assert_eq!(put_together(was, changed(was, now)), now, "{was:?} to {now:?}");
            }
        }
        assert_eq!(changed("a\nb\nc", "a\nx\nc"), (1, 1, vec!["x"]));
    }
}
