//! Shared filesystem, mutex, metadata, and incremental line-framing utilities.

use std::fs::{Metadata, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks a mutex, recovering the inner value if a previous holder panicked.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_atomic_inner(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    if private {
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(bytes)?;
    file.flush()?;
    std::fs::rename(&tmp, path)
}

/// Atomically writes `bytes` to `path` via a sibling `.tmp` file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_inner(path, bytes, false)
}

/// Atomically writes `bytes` to `path` via a sibling `0o600` `.tmp` file.
pub(crate) fn write_atomic_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_inner(path, bytes, true)
}

/// File modification timestamp in nanoseconds since the Unix epoch.
pub(crate) fn mtime_ns(m: &Metadata) -> i128 {
    m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128
}

/// Parses a `YYYY-MM-DDTHH:MM:SS` UTC timestamp into Unix epoch seconds.
pub(crate) fn parse_utc_iso_secs(date: &str) -> Option<i64> {
    let date = std::ffi::CString::new(date).ok()?;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let end = unsafe { libc::strptime(date.as_ptr(), c"%Y-%m-%dT%H:%M:%S".as_ptr(), &mut tm) };
    if end.is_null() || unsafe { *end } != 0 {
        return None;
    }
    Some(unsafe { libc::timegm(&mut tm) })
}

/// Lightweight file identity and modification snapshot for incremental log readers.
#[derive(Clone, Copy)]
pub(crate) struct FileStat {
    pub inode: u64,
    pub len: u64,
    pub modified: i128,
}

impl FileStat {
    pub(crate) fn from_metadata(m: &Metadata) -> Self {
        Self {
            inode: m.ino(),
            len: m.len(),
            modified: mtime_ns(m),
        }
    }
}

/// Incremental newline framer with a zero-copy fast path and oversized-line skipping.
#[derive(Default)]
pub(crate) struct LineFramer {
    partial: Vec<u8>,
    skipping: bool,
}

const FRAMER_SHRINK_THRESHOLD: usize = 64 * 1024;

impl LineFramer {
    fn clear_partial(&mut self) {
        self.partial.clear();
        if self.partial.capacity() > FRAMER_SHRINK_THRESHOLD {
            self.partial.shrink_to(0);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.clear_partial();
        self.skipping = false;
    }

    pub(crate) fn reset_skipping(&mut self) {
        self.clear();
        self.skipping = true;
    }

    pub(crate) fn partial_len(&self) -> usize {
        self.partial.len()
    }

    pub(crate) fn skipping(&self) -> bool {
        self.skipping
    }

    pub(crate) fn feed(&mut self, bytes: &[u8], max_line: usize, mut on_line: impl FnMut(&[u8])) {
        for chunk in bytes.split_inclusive(|b| *b == b'\n') {
            let end = chunk.last() == Some(&b'\n');
            if self.partial.is_empty() && end && !self.skipping && chunk.len() <= max_line {
                on_line(chunk);
                continue;
            }
            if !self.skipping {
                if self.partial.len() + chunk.len() <= max_line {
                    self.partial.extend_from_slice(chunk);
                } else {
                    self.clear_partial();
                    self.skipping = true;
                }
            }
            if end {
                if !self.skipping {
                    let line = std::mem::take(&mut self.partial);
                    on_line(&line);
                }
                self.skipping = false;
            }
        }
    }
}
