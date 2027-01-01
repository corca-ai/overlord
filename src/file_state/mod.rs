//! On-demand, read-only agent state. Only open rollout files are candidates;
//! historic files sharing a cwd never select an arbitrary live conversation.

mod activity;
mod checkpoint;
mod claude_session;
mod codex;
mod earlier;
pub(crate) mod links;
mod log;
mod parse;
mod sessions;
pub(crate) mod story;
mod subagents;
mod tracker;
mod url_host;
mod watch;

#[cfg(test)]
mod tests;

pub(crate) use activity::{clip_activity, format_activity, short_tool_name};
pub(crate) use codex::title_state_word;
pub(crate) use links::sanitize_links;
pub use overlord_core::RecentLink;
pub(crate) use parse::request_prefix;
pub use tracker::Tracker;
pub use watch::{Watch, Watched};

/// What the sizes below are measured in: a MiB. Tests use a sixteenth, which keeps every
/// proportion and spares them transcripts of tens of MiB.
pub(super) const UNIT: u64 = if cfg!(test) { 64 * 1024 } else { 1024 * 1024 };
pub(super) const TAIL: u64 = 4 * UNIT;
/// The most transcript read in one go to bring a log up to date: forward from where
/// it was last read (exact, and the normal case, restarts included, thanks to the
/// checkpoints), or backwards from the end for one never seen before. About half a
/// second of parsing. A log further behind than this starts over from its tail.
pub(super) const RECOVER: u64 = 256 * UNIT;
pub(super) const CHUNK: usize = UNIT as usize / 2;
/// Checkpoints are written at most this often. A stale one costs only the re-reading
/// of what was appended since.
pub(super) const SAVE_EVERY: u64 = 30_000;
/// A checkpoint whose transcript no pane holds open is kept this long, in case the
/// pane is merely missing from a scan.
pub(super) const KEEP_UNUSED: u64 = 24 * 60 * 60 * 1000;
pub(super) const CHECKPOINT_VERSION: u64 = 2;
pub(super) const MAX_RECORD: usize = UNIT as usize;
/// A record arriving on the live tail may be as large as the tail read itself: a
/// prompt with a pasted image is a few MiB of base64 and must still register as a
/// request. (The startup reverse search keeps the smaller bound its windows overlap by.)
pub(super) const LIVE_RECORD: usize = TAIL as usize;

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub kind: &'static str,
    pub since: u64,
    pub approx: bool,
    pub source: &'static str,
    pub session_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Task {
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

impl Task {
    pub(super) fn finish(&mut self, at: u64) {
        if self.finished_at.is_none() && at >= self.started_at {
            self.finished_at = Some(at);
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Observation {
    pub state: Option<State>,
    pub latest_request: Option<String>,
    pub latest_response: Option<String>,
    pub activity: Option<String>,
    pub task: Option<Task>,
    pub pending_questions: usize,
    pub recent_links: Vec<RecentLink>,
    /// Where all this was read.
    pub transcript: Option<std::path::PathBuf>,
}
