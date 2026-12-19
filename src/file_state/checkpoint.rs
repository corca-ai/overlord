use super::log::Log;
use super::{RecentLink, State, Task};
use crate::procs::Agent;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// What a log knew at `offset`, saved so that a restarted daemon reads on from there
/// instead of reconstructing the turn in progress from the end of the transcript.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Checkpoint {
    pub(super) path: PathBuf,
    /// When a pane last held this transcript open, to the hour.
    pub(super) used_at: u64,
    pub(super) inode: u64,
    pub(super) offset: u64,
    pub(super) modified: i64,
    /// Hashes of the transcript's first bytes and of those just before `offset`.
    /// Transcripts are only appended to, so a file that still has both is the one
    /// this was read from.
    pub(super) head: u64,
    pub(super) seam: u64,
    /// Bytes of an unfinished record before `offset`, read again after a restore.
    pub(super) partial: u64,
    pub(super) skipping: bool,
    pub(super) cwd: String,
    pub(super) session_id: Option<String>,
    pub(super) user: bool,
    pub(super) agent: Option<String>,
    pub(super) latest_request: Option<String>,
    pub(super) latest_response: Option<String>,
    #[serde(default)]
    pub(super) activity: Option<String>,
    pub(super) state: Option<(String, u64)>,
    pub(super) task: Option<Task>,
    #[serde(default)]
    pub(super) last_stop_error: bool,
    #[serde(default)]
    pub(super) turn_ended: Option<u64>,
    pub(super) turn_id: Option<String>,
    pub(super) questions: Value,
    #[serde(default)]
    pub(super) recent_links: Vec<RecentLink>,
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn fingerprint(f: &mut File, offset: u64) -> std::io::Result<(u64, u64)> {
    let mut read = |from: u64, len: u64| -> std::io::Result<u64> {
        let mut bytes = Vec::new();
        f.seek(SeekFrom::Start(from))?;
        (&mut *f).take(len).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != len {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        Ok(fnv(&bytes))
    };
    let (head, seam) = (offset.min(4096), offset.min(64));
    Ok((read(0, head)?, read(offset - seam, seam)?))
}

fn agent_to_str(agent: Agent) -> &'static str {
    match agent {
        Agent::Codex => "codex",
        Agent::Pi => "pi",
        Agent::Claude => "claude",
        Agent::Agy => "agy",
    }
}

fn parse_checkpoint_agent(raw: Option<&str>) -> Option<Option<Agent>> {
    match raw {
        None => Some(None),
        Some("codex") => Some(Some(Agent::Codex)),
        Some("pi") => Some(Some(Agent::Pi)),
        Some(_) => None,
    }
}

fn parse_checkpoint_state(raw: Option<(String, u64)>, session_id: &Option<String>) -> Option<Option<State>> {
    let Some((kind, since)) = raw else {
        return Some(None);
    };
    let kind = match kind.as_str() {
        "working" => "working",
        "idle" => "idle",
        _ => return None,
    };
    Some(Some(State {
        kind,
        since,
        approx: true,
        source: "codex_rollout",
        session_id: session_id.clone(),
    }))
}

fn verify_checkpoint_file(c: &Checkpoint) -> Option<()> {
    let mut f = File::open(&c.path).ok()?;
    let m = f.metadata().ok()?;
    let valid = m.ino() == c.inode
        && m.len() >= c.offset
        && c.partial <= c.offset
        && fingerprint(&mut f, c.offset).ok()? == (c.head, c.seam);
    valid.then_some(())
}

impl Log {
    fn current_fingerprint(&self, path: &Path) -> Option<(u64, u64)> {
        let mut f = File::open(path).ok()?;
        let m = f.metadata().ok()?;
        (m.ino() == self.inode && m.len() >= self.offset)
            .then(|| fingerprint(&mut f, self.offset).ok())
            .flatten()
    }

    pub(super) fn checkpoint(&self, path: &Path, now: u64) -> Option<Checkpoint> {
        let (head, seam) = self.current_fingerprint(path)?;
        Some(Checkpoint {
            path: path.into(),
            used_at: now,
            inode: self.inode,
            offset: self.offset,
            modified: self.modified as i64,
            head,
            seam,
            partial: self.framer.partial_len() as u64,
            skipping: self.framer.skipping(),
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            user: self.user,
            agent: self.agent.map(|a| agent_to_str(a).into()),
            latest_request: self.latest_request.clone(),
            latest_response: self.latest_response.clone(),
            activity: self.activity.clone(),
            state: self.state.as_ref().map(|s| (s.kind.into(), s.since)),
            task: self.task.clone(),
            last_stop_error: self.last_stop_error,
            turn_ended: self.turn_ended,
            turn_id: self.turn_id.clone(),
            questions: serde_json::to_value(&self.questions).ok()?,
            recent_links: self.recent_links.clone(),
        })
    }

    /// `None` when the transcript is no longer the file the checkpoint describes.
    pub(super) fn restore(c: Checkpoint) -> Option<Self> {
        verify_checkpoint_file(&c)?;
        let agent = parse_checkpoint_agent(c.agent.as_deref())?;
        let state = parse_checkpoint_state(c.state, &c.session_id)?;
        let mut framer = crate::fs_util::LineFramer::default();
        if c.skipping {
            framer.reset_skipping();
        }
        Some(Self {
            inode: c.inode,
            offset: c.offset - c.partial,
            modified: i128::from(c.modified),
            framer,
            cwd: c.cwd,
            session_id: c.session_id,
            user: c.user,
            agent,
            latest_request: c.latest_request,
            latest_response: c.latest_response,
            activity: c.activity,
            state,
            task: c.task,
            last_stop_error: c.last_stop_error,
            turn_ended: c.turn_ended,
            turn_id: c.turn_id,
            questions: serde_json::from_value(c.questions).ok()?,
            recent_links: c.recent_links,
        })
    }
}
