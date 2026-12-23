//! Whether agents a Claude Code session started are still at work. Each keeps a
//! transcript of its own beside the session's, and closes every turn the way the main
//! one does: with a final answer, or with the mark of an interrupt.

use super::log::is_final_answer;
use super::parse::is_interrupt;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// One that stopped without a word (its session crashed) is not waited for longer.
const SILENT: Duration = Duration::from_secs(60 * 60);
/// The session takes a moment to go on with what a finished agent reported.
const HANDOVER: Duration = Duration::from_secs(5);
const TAIL: u64 = 128 * 1024;

/// `transcript` is the session's own: `<id>.jsonl`, its agents' are in `<id>/subagents/`.
pub(super) fn at_work(transcript: &Path, now: SystemTime) -> bool {
    let Ok(dir) = std::fs::read_dir(transcript.with_extension("").join("subagents")) else {
        return false;
    };
    dir.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .any(|p| is_at_work(&p, now).unwrap_or(false))
}

fn is_at_work(path: &Path, now: SystemTime) -> Option<bool> {
    let modified = path.metadata().ok()?.modified().ok()?;
    let quiet = now.duration_since(modified).unwrap_or_default();
    if quiet > SILENT {
        return Some(false);
    }
    Some(quiet < HANDOVER || !turn_ended(&tail(path)?))
}

fn tail(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// A tail without a whole record is inside a large one: a tool's result, mid-turn.
fn turn_ended(tail: &[u8]) -> bool {
    tail.rsplit(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|v| matches!(v["type"].as_str(), Some("user" | "assistant")))
        .is_some_and(|v| is_final_answer(&v) || is_interrupt(&v))
}
