//! What the program in a watched pane copies, for the clipboard of the device that is
//! watching. Two sources: OSC 52 sequences in the pane's own output (tmux drops them
//! unless `set-clipboard` is on), and the paste buffers that `tmux load-buffer` fills.

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

use crate::tmux;

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);
const MAX_COPY: usize = 1024 * 1024;
const MAX_ENCODED: usize = MAX_COPY / 3 * 4 + 64;
// Control mode writes control bytes and backslashes in octal, and never splits one escape.
const START: &str = "\\033]52;";
const ENDS: [&str; 2] = ["\\007", "\\033"];

/// Finds OSC 52 sequences in a pane's output, which arrives in arbitrary pieces.
#[derive(Default)]
pub(super) struct Osc52 {
    /// The sequence being received, or the last few bytes, where one may have begun.
    held: String,
    open: bool,
    searched: usize,
}

impl Osc52 {
    /// The text of the last sequence that `chunk` completes.
    pub(super) fn feed(&mut self, chunk: &str) -> Option<String> {
        self.held.push_str(chunk);
        let mut copied = None;
        while self.open || self.begin() {
            let rest = &self.held[self.searched..];
            let Some(end) = ENDS.iter().filter_map(|end| rest.find(end)).min() else {
                self.searched = self.held.len();
                if self.held.len() > MAX_ENCODED {
                    *self = Self::default();
                }
                break;
            };
            let sequence: String = self.held.drain(..self.searched + end).collect();
            self.open = false;
            copied = decode(&sequence).or(copied);
        }
        copied
    }

    fn begin(&mut self) -> bool {
        let found = self.held.find(START);
        let mut used = found.map_or_else(
            || self.held.len().saturating_sub(START.len() - 1),
            |at| at + START.len(),
        );
        while !self.held.is_char_boundary(used) {
            used += 1;
        }
        self.held.drain(..used);
        self.open = found.is_some();
        self.searched = 0;
        self.open
    }
}

/// `sequence` is `<selection>;<base64>`. A `?` asks to read the clipboard, which is never
/// answered; like an empty text, it is not a copy.
fn decode(sequence: &str) -> Option<String> {
    let (_, data) = sequence.split_once(';')?;
    // Tools that wrap their base64 are accepted, as tmux does.
    let data = data.replace("\\015", "").replace("\\012", "");
    accept(BASE64.decode(data).ok()?)
}

fn accept(bytes: Vec<u8>) -> Option<String> {
    String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.is_empty() && text.len() <= MAX_COPY)
}

/// The buffer a notification says was filled, if it is one tmux named itself. Those are
/// tmux's clipboard; a buffer with a name of its own is some program's storage, such as
/// the one `tmux::paste` uses.
pub(super) fn changed_buffer(line: &str) -> Option<&str> {
    line.strip_prefix("%paste-buffer-changed ").filter(|name| {
        name.strip_prefix("buffer")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
    })
}

pub(super) fn read_buffer(name: &str) -> Option<String> {
    accept(tmux::run(&["show-buffer", "-b", name]).ok()?.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    // As `tmux -C` writes them (3.7c), for "한글 copy\nline2".
    const TEXT: &str = "한글 copy\nline2";
    const DATA: &str = "7ZWc6riAIGNvcHkKbGluZTI=";

    fn feed(chunks: &[&str]) -> Vec<Option<String>> {
        let mut osc = Osc52::default();
        chunks.iter().map(|chunk| osc.feed(chunk)).collect()
    }

    #[test]
    fn reads_every_form_of_the_sequence() {
        for (before, after) in [
            ("\\033]52;c;", "\\007"),
            ("\\033]52;;", "\\033\\134"),
            ("\\033Ptmux;\\033\\033]52;c;", "\\007\\033\\134"),
            ("한 output \\033[1m\\033]52;p;", "\\007more"),
        ] {
            assert_eq!(
                feed(&[&format!("{before}{DATA}{after}")]),
                [Some(TEXT.into())],
                "{before}"
            );
        }
        let wrapped = DATA.replace("Cop", "\\015\\012Cop").replacen("IG", "\\012IG", 1);
        assert_eq!(feed(&[&format!("\\033]52;c;{wrapped}\\007")]), [Some(TEXT.into())]);
        let unpadded = DATA.trim_end_matches('=');
        assert_eq!(feed(&[&format!("\\033]52;c;{unpadded}\\007")]), [Some(TEXT.into())]);
    }

    #[test]
    fn joins_a_sequence_split_anywhere() {
        let whole = format!("\\033]52;c;{DATA}\\007");
        // An escape is never split; anything after it can be.
        for at in 4..whole.len() - 4 {
            assert_eq!(feed(&[&whole[..at], &whole[at..]]), [None, Some(TEXT.into())], "{at}");
        }
        assert_eq!(
            feed(&["\\033", "]52", ";c;", DATA, "\\007"]).last(),
            Some(&Some(TEXT.into()))
        );
    }

    #[test]
    fn the_last_of_several_copies_counts() {
        let two = format!("\\033]52;c;eA==\\007 \\033]52;c;{DATA}\\007");
        assert_eq!(
            feed(&[&two, "text", "\\033]52;c;eA==\\007"]),
            [Some(TEXT.into()), None, Some("x".into())]
        );
    }

    #[test]
    fn ignores_what_is_not_a_copy() {
        for data in ["?", "", "not base64!", "/w=="] {
            assert_eq!(feed(&[&format!("\\033]52;c;{data}\\007")]), [None], "{data}");
        }
        assert_eq!(feed(&["\\033]0;title\\007 ]52;c;eA==\\007"]), [None]);
    }

    #[test]
    fn gives_up_on_an_endless_sequence() {
        let mut osc = Osc52::default();
        osc.feed("\\033]52;c;");
        let chunk = "A".repeat(64 * 1024);
        for _ in 0..40 {
            assert_eq!(osc.feed(&chunk), None);
            assert!(osc.held.len() <= MAX_ENCODED + chunk.len());
        }
        assert_eq!(osc.feed("\\007\\033]52;c;eA==\\007"), Some("x".into()));
    }

    #[test]
    fn only_automatic_buffers_are_the_clipboard() {
        assert_eq!(changed_buffer("%paste-buffer-changed buffer12"), Some("buffer12"));
        for line in [
            "%paste-buffer-changed overlord-1-2",
            "%paste-buffer-changed buffer",
            "%paste-buffer-changed buffer1x",
            "%paste-buffer-deleted buffer1",
            "%output %1 buffer1",
        ] {
            assert_eq!(changed_buffer(line), None, "{line}");
        }
    }
}
