//! A Muse worker holds both a registry entry and a lock in its active session.
use super::{Observation, State, Task};
use crate::procs;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

fn regular(path: &Path) -> Option<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

fn registry(path: &Path) -> bool {
    path.extension().is_some_and(|s| s == "json") && path.parent().is_some_and(|p| p.ends_with("muse/sessions"))
}

fn session(pid: i32, held: &[PathBuf]) -> Option<(String, PathBuf)> {
    let mut entries = held.iter().filter(|p| registry(p));
    let entry: Value = serde_json::from_reader(regular(entries.next()?)?.take(65536)).ok()?;
    if entries.next().is_some() || entry["process_generation_hint"] != format!("pid={pid}") {
        return None;
    }
    let id = entry["session_id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)?;
    let mut dirs = held
        .iter()
        .filter(|p| p.ends_with(".session.lock"))
        .filter_map(|p| p.parent());
    let dir = dirs.next()?;
    if dirs.any(|other| other != dir) || dir.file_name()?.to_str()? != id {
        return None;
    }
    Some((id.into(), dir.join("session.jsonl")))
}

#[derive(Default)]
struct Turn {
    waiting: bool,
    started: Option<u64>,
    finished: Option<u64>,
    at: Option<u64>,
}

impl Turn {
    fn record(&mut self, row: &Value) {
        let payload = &row["payload"];
        let event = &payload["event"];
        let Some(at) = row["recorded_at"].as_u64().map(|us| us / 1000) else {
            return;
        };
        if row["payload_type"] == "runtime.user_intent.accepted" {
            self.started = Some(at);
            self.finished = None;
            self.waiting = false;
        } else if row["payload_type"] == "runtime.session" && payload["kind"] == "run" {
            match event["kind"].as_str().unwrap_or_default() {
                "terminal" => {
                    self.finished = Some(at);
                    self.waiting = false;
                    if self.started.is_none() {
                        self.started = event["turn_duration_ms"].as_u64().and_then(|n| at.checked_sub(n));
                    }
                }
                s if s.ends_with("_prompt_requested") => self.waiting = true,
                s if s.ends_with("_prompt_settled") => self.waiting = false,
                _ => return,
            }
        } else {
            return;
        }
        self.at = Some(at);
    }

    fn read(path: &Path) -> Option<Self> {
        const LIMIT: u64 = 1024 * 1024;
        let mut file = regular(path)?;
        let end = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(end.saturating_sub(LIMIT))).ok()?;
        let mut bytes = Vec::new();
        file.take(LIMIT).read_to_end(&mut bytes).ok()?;
        let mut turn = Self::default();
        for line in String::from_utf8_lossy(&bytes).lines() {
            if (line.contains("user_intent.accepted") || line.contains("terminal") || line.contains("_prompt_"))
                && let Ok(row) = serde_json::from_str(line)
            {
                turn.record(&row);
            }
        }
        Some(turn)
    }

    fn kind(&self, title: &str) -> &'static str {
        if self.waiting {
            "needs_you"
        } else if self.finished.is_none() || matches!(title.chars().next(), None | Some('\u{2800}'..='\u{28ff}')) {
            "working"
        } else {
            "idle"
        }
    }
}

pub(super) fn observe(pid: i32, title: &str) -> Option<Observation> {
    let held = procs::open_files_matching(pid, |p| registry(p) || p.ends_with(".session.lock"));
    let (id, log) = session(pid, &held)?;
    let turn = Turn::read(&log).unwrap_or_default();
    let kind = turn.kind(title);
    Some(Observation {
        state: Some(State {
            kind,
            since: turn.at.unwrap_or_else(crate::now_ms),
            approx: false,
            source: "muse_session",
            session_id: Some(id),
        }),
        pending_questions: usize::from(turn.waiting),
        task: turn.started.filter(|_| kind == "idle").map(|started_at| Task {
            started_at,
            finished_at: turn.finished,
        }),
        ..Observation::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_closed_turn_requires_a_still_title_and_no_pending_question() {
        let mut t = Turn::default();
        let event = |kind| json!({"recorded_at":9000000,"payload_type":"runtime.session","payload":{"kind":"run","event":{"kind":kind,"turn_duration_ms":100}}});
        assert_eq!(t.kind("Muse"), "working");
        t.record(&event("terminal"));
        assert_eq!(t.started, Some(8900));
        assert_eq!(t.kind("⠏ Muse"), "working");
        assert_eq!(t.kind(""), "working");
        assert_eq!(t.kind("Muse"), "idle");
        t.record(&json!({"recorded_at":10000000,"payload_type":"runtime.user_intent.accepted"}));
        t.record(&event("approval_prompt_requested"));
        assert_eq!(t.kind("Muse"), "needs_you");
        t.record(&event("approval_prompt_settled"));
        assert_eq!(t.kind("Muse"), "working");
    }
}

#[test]
fn both_open_files_and_the_registered_pid_must_agree() {
    let dir = std::env::temp_dir().join(format!("muse-test-{}", std::process::id()));
    let entry = dir.join("muse/sessions/one.json");
    let lock = dir.join("one/.session.lock");
    std::fs::create_dir_all(dir.join("muse/sessions")).unwrap();
    std::fs::write(&entry, r#"{"session_id":"one","process_generation_hint":"pid=42"}"#).unwrap();
    assert!(session(42, std::slice::from_ref(&entry)).is_none());
    let held = [entry, lock.clone(), lock];
    assert!(session(41, &held).is_none());
    assert_eq!(session(42, &held).unwrap().0, "one");
    std::fs::remove_dir_all(dir).unwrap();
}
