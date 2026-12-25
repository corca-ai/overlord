//! Notices that an agent's files changed, so that its state is looked at then and not at the
//! next regular time. It only asks for the files' times, twice a second at most and only while
//! somebody looks: that costs a few microseconds and is the same on macOS and Linux.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long after the last look a change is worth another one.
/// A file that only holds a state, and is written only when that changes.
pub(super) const STATE: Duration = Duration::from_millis(500);
/// A log that is the only word on a state, and is written all through a turn.
pub(super) const STATE_LOG: Duration = Duration::from_secs(2);
/// A transcript that tells what is said and done, but not the state.
pub(super) const TRANSCRIPT: Duration = Duration::from_secs(5);

/// A file or folder, and how soon a change of it matters.
pub type Watched = (PathBuf, Duration);

type Stamp = Option<(u64, u64, i64, i64)>;

fn stamp(path: &Path) -> Stamp {
    let m = path.metadata().ok()?;
    Some((m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

#[derive(Default)]
pub struct Watch(Vec<(Watched, Stamp)>);

impl Watch {
    /// Watches these from now on. What a file was before is kept if it was watched already:
    /// it may have changed again while it was read.
    pub fn set(&mut self, files: Vec<Watched>) {
        let mut before = std::mem::take(&mut self.0);
        let now = files.into_iter().map(|file| {
            let known = before.iter().position(|(old, _)| old.0 == file.0);
            let stamp = known.map_or_else(|| stamp(&file.0), |at| before.swap_remove(at).1);
            (file, stamp)
        });
        self.0 = now.collect();
    }

    /// How soon the most urgent change since the last time matters.
    pub fn changed(&mut self) -> Option<Duration> {
        let mut soonest: Option<Duration> = None;
        for ((path, gap), seen) in &mut self.0 {
            let now = stamp(path);
            if now != *seen {
                *seen = now;
                soonest = Some(soonest.map_or(*gap, |s| s.min(*gap)));
            }
        }
        soonest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_change_is_noticed_once_and_the_most_urgent_counts() {
        let dir = crate::state_file("watched");
        fs::create_dir_all(&dir).unwrap();
        let (state, log, later) = (dir.join("1.json"), dir.join("log"), dir.join("not-yet"));
        fs::write(&state, "busy").unwrap();
        fs::write(&log, "a").unwrap();
        let files = || {
            vec![
                (log.clone(), TRANSCRIPT),
                (state.clone(), STATE),
                (later.clone(), STATE_LOG),
            ]
        };
        let mut watch = Watch::default();
        watch.set(files());
        assert_eq!(watch.changed(), None);
        fs::write(&log, "ab").unwrap();
        assert_eq!(watch.changed(), Some(TRANSCRIPT));
        fs::write(&log, "abc").unwrap();
        fs::write(&state, "a new state").unwrap();
        watch.set(files());
        assert_eq!(watch.changed(), Some(STATE), "also what changed during the look");
        assert_eq!(watch.changed(), None);
        fs::write(&later, "").unwrap();
        assert_eq!(watch.changed(), Some(STATE_LOG), "a file that was not there");
        fs::remove_file(&state).unwrap();
        assert_eq!(watch.changed(), Some(STATE), "a file that is gone");
    }
}
