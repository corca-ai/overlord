//! What a Claude Code process says of itself in `sessions/<pid>.json`. A conversation sent to
//! the background goes on in another process: the file of the one in the pane then keeps the
//! status it had, usually busy, and only names the job.

use super::State;
use super::parse::timestamp;
use super::sessions::{is_valid_claude_session_id, parse_claude_state};
use crate::procs;
use serde_json::Value;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) struct ClaudeSession {
    pub(super) state: Option<State>,
    pub(super) id: Option<String>,
    /// The file of the background process that has the conversation now.
    pub(super) job: Option<PathBuf>,
}

/// Claude Code writes the file in place, so one that makes no sense may be half written.
fn read(path: &Path) -> Option<Value> {
    read_whole(|| {
        const MAX: u64 = 64 * 1024;
        let mut bytes = Vec::new();
        File::open(path).ok()?.take(MAX + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= MAX).then_some(bytes)
    })
}

fn read_whole(mut look: impl FnMut() -> Option<Vec<u8>>) -> Option<Value> {
    for _ in 0..3 {
        let bytes = look()?;
        if let Ok(v) = serde_json::from_slice(&bytes) {
            return Some(v);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

/// `Wed Dec 23 21:05:27 2026`, in UTC.
fn proc_start_secs(text: &str) -> Option<u64> {
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let words: Vec<_> = text.split_whitespace().collect();
    let [_, month, day, time, year] = words[..] else {
        return None;
    };
    let month = MONTHS.find(month).filter(|_| month.len() == 3)? / 3 + 1;
    timestamp(&format!("{year}-{month:02}-{day:0>2}T{time}Z")).map(|ms| ms / 1000)
}

/// Session files survive crashes and PID reuse, so the birth of the process has to agree.
/// `startedAt` is later than that where a process restarted in place or waited as a spare.
fn is_of_process(v: &Value, pid: i32, start: u64) -> bool {
    let began = v["startedAt"].as_u64().map(|ms| ms / 1000);
    let born = v["procStart"].as_str().and_then(proc_start_secs);
    v["pid"].as_i64() == Some(i64::from(pid)) && [began, born].iter().flatten().any(|at| at.abs_diff(start) <= 10)
}

fn of_live_process(v: &Value) -> Option<ClaudeSession> {
    let pid = i32::try_from(v["pid"].as_i64()?).ok()?;
    let start = procs::bsd_info(pid)?.start_secs;
    is_of_process(v, pid, start).then(|| parse(v, start))
}

fn parse(v: &Value, start: u64) -> ClaudeSession {
    let id = v["sessionId"].as_str().map(String::from);
    ClaudeSession {
        state: parse_claude_state(v, start, &id),
        id,
        job: None,
    }
}

fn job_session(claude_home: &Path, job: &str) -> Option<ClaudeSession> {
    std::fs::read_dir(claude_home.join("sessions"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .find_map(|path| {
            let v = read(&path).filter(|v| v["jobId"] == job)?;
            Some(ClaudeSession {
                job: Some(path),
                ..of_live_process(&v)?
            })
        })
}

/// A job whose process is gone does nothing, whatever was written last.
fn ended_job(claude_home: &Path, job: &str, parked: &ClaudeSession) -> ClaudeSession {
    let known = read(&claude_home.join("jobs").join(job).join("state.json")).unwrap_or_default();
    let id = known["sessionId"].as_str().map(String::from).or(parked.id.clone());
    let since = known["updatedAt"].as_str().and_then(timestamp);
    ClaudeSession {
        state: since.or(parked.state.as_ref().map(|s| s.since)).map(|since| State {
            kind: "idle",
            since,
            approx: false,
            source: "claude_job",
            session_id: id.clone(),
        }),
        id,
        job: None,
    }
}

pub(super) fn claude(claude_home: &Path, pid: i32, start: u64) -> Option<ClaudeSession> {
    let v = read(&claude_home.join(format!("sessions/{pid}.json")))?;
    if !is_of_process(&v, pid, start) {
        return None;
    }
    let own = parse(&v, start);
    let Some(job) = v["parkedJobId"].as_str().filter(|id| is_valid_claude_session_id(id)) else {
        return Some(own);
    };
    let moved = job_session(claude_home, job).unwrap_or_else(|| ended_job(claude_home, job, &own));
    // The later word counts, should the pane's own process go on by itself again.
    let since = |s: &ClaudeSession| s.state.as_ref().map(|s| s.since);
    let resumed = since(&moved).is_some_and(|at| since(&own) > Some(at));
    Some(if resumed { own } else { moved })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_written_file_is_read_again() {
        let mut looks = ["", "{\"pid\":", "{\"pid\": 7}"].into_iter();
        let found = read_whole(|| looks.next().map(Into::into));
        assert_eq!(found.map(|v| v["pid"].clone()), Some(7.into()));
        assert_eq!(read_whole(|| Some(b"{\"pid\":".to_vec())), None);
    }
}
