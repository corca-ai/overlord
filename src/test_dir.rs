//! A temporary folder for each unit test, removed when the test's thread ends.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn create() -> Dir {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "overlord-test-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    Dir(dir.canonicalize().expect("a temporary folder"))
}

pub(crate) fn path() -> PathBuf {
    thread_local!(static DIR: Dir = create());
    DIR.with(|d| d.0.clone())
}
