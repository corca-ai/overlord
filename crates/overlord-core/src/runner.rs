//! Stateless JSON-over-stdio CLI runner and file-state drop reader.

use crate::traits::Observation;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

pub const DEFAULT_MAX_STDOUT: usize = 256 * 1024;
const POLL_STEP: Duration = Duration::from_millis(15);
const DRAIN_GRACE: Duration = Duration::from_millis(500);

/// Ends a child that was started with `process_group(0)`, and whatever it started itself.
pub fn kill_process_group(child: &mut Child) {
    if let Ok(pgid) = i32::try_from(child.id())
        && pgid > 0
    {
        // SAFETY: `child` was spawned with `process_group(0)` so `-pgid` targets only its group.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                kill_process_group(child);
                return Err(format!("timed out after {}ms", timeout.as_millis()));
            }
            Ok(None) => std::thread::sleep(POLL_STEP),
            Err(e) => return Err(format!("wait failed: {e}")),
        }
    }
}

struct BoundedDrain {
    bytes: Arc<Mutex<Vec<u8>>>,
    done: mpsc::Receiver<Result<(), String>>,
}

/// Reads the pipe to its end. More than `max_bytes` is an error, or left out with `cut`.
fn drain_pipe(mut reader: impl Read, sink: &Mutex<Vec<u8>>, max_bytes: usize, cut: bool) -> Result<(), String> {
    let mut chunk = [0u8; 8192];
    let mut total = 0usize;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                let room = max_bytes.saturating_sub(total).min(n);
                total += n;
                if total > max_bytes && !cut {
                    return Err(format!("stdout exceeded {max_bytes} bytes"));
                }
                sink.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend_from_slice(&chunk[..room]);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("read stdout: {e}")),
        }
    }
}

impl BoundedDrain {
    fn start(reader: impl Read + Send + 'static, max_bytes: usize, cut: bool) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (tx, done) = mpsc::channel();
        let sink = Arc::clone(&bytes);
        let _ = std::thread::Builder::new()
            .name("ext-drain".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let _ = tx.send(drain_pipe(reader, &sink, max_bytes, cut));
            });
        Self { bytes, done }
    }

    fn collect(self, child: &mut Child) -> Result<Vec<u8>, String> {
        match self.done.recv_timeout(DRAIN_GRACE) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(e),
            Err(_) => kill_process_group(child),
        }
        Ok(std::mem::take(
            &mut *self.bytes.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
        ))
    }
}

fn spawn_stdin_writer(stdin: Option<std::process::ChildStdin>, input: Vec<u8>) {
    if let Some(mut stdin) = stdin {
        let _ = std::thread::Builder::new()
            .name("ext-stdin".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                let _ = stdin.write_all(&input);
            });
    }
}

/// Runs a stateless extension command with one JSON object on stdin and parses
/// one JSON object from stdout under hard timeout and byte-size bounds.
pub fn run_cli(
    ext_dir: &Path,
    command: &str,
    stdin_json: &Value,
    timeout_ms: u64,
    max_bytes: usize,
) -> Result<Value, String> {
    let input = serde_json::to_vec(stdin_json).map_err(|e| format!("encode stdin: {e}"))?;
    let path = std::env::join_paths(crate::manifest::program_dirs()).map_err(|e| format!("PATH: {e}"))?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", command])
        .env("PATH", path)
        .current_dir(ext_dir)
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn failed: {e}"))?;
    let stdout = child.stdout.take().ok_or_else(|| "missing stdout".to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| "missing stderr".to_string())?;
    let out_drain = BoundedDrain::start(stdout, max_bytes, false);
    let err_drain = BoundedDrain::start(stderr, 4096, true);
    spawn_stdin_writer(child.stdin.take(), input);
    let status = wait_with_timeout(&mut child, Duration::from_millis(timeout_ms))?;
    let out_bytes = out_drain.collect(&mut child)?;
    let err_bytes = err_drain.collect(&mut child).unwrap_or_default();
    if !status.success() {
        let err = String::from_utf8_lossy(&err_bytes);
        return Err(format!("exit {}: {}", status.code().unwrap_or(-1), err.trim()));
    }
    if out_bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out_bytes).map_err(|e| format!("invalid stdout JSON: {e}"))
}

fn read_bounded(reader: impl Read, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read stdout: {e}"))?;
    if buf.len() > max_bytes {
        return Err(format!("stdout exceeded {max_bytes} bytes"));
    }
    Ok(buf)
}

const FILE_DROP_MAX_AGE: Duration = Duration::from_secs(300);

/// Reads an atomic file-drop agent observation from `<state_dir>/<ext_id>/<pane>.json`.
/// Rejects symlinks/FIFOs, and a file older than `born`, which is about an earlier program of
/// the pane. Without `born` nobody knows whether the program still runs, so only a file of the
/// last `FILE_DROP_MAX_AGE` counts. Also tells when it was written, in Unix milliseconds.
pub fn read_file_drop(
    state_dir: &Path,
    ext_id: &str,
    pane: &str,
    born: Option<SystemTime>,
) -> Option<(Observation, u64)> {
    if !crate::manifest::is_valid_id(ext_id) {
        return None;
    }
    let safe_pane = pane.strip_prefix('%').unwrap_or(pane);
    if !safe_pane.bytes().all(|b| b.is_ascii_digit()) || safe_pane.is_empty() {
        return None;
    }
    let path = state_dir.join(ext_id).join(format!("{safe_pane}.json"));
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let written = meta.modified().ok()?;
    let oldest = born.or_else(|| SystemTime::now().checked_sub(FILE_DROP_MAX_AGE));
    if oldest.is_some_and(|oldest| written < oldest) {
        return None;
    }
    let file = std::fs::File::open(&path).ok()?;
    let bytes = read_bounded(file, 64 * 1024).ok()?;
    let seen = serde_json::from_slice(&bytes).ok()?;
    let written = written.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some((seen, u64::try_from(written.as_millis()).ok()?))
}
