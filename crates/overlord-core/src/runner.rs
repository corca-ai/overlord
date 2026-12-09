//! Stateless JSON-over-stdio CLI runner and file-state drop reader.

use crate::traits::Observation;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_STDOUT: usize = 256 * 1024;
const POLL_STEP: Duration = Duration::from_millis(15);

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {}ms", timeout.as_millis()));
            }
            Ok(None) => std::thread::sleep(POLL_STEP),
            Err(e) => return Err(format!("wait failed: {e}")),
        }
    }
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
    let mut child = Command::new("/bin/sh")
        .args(["-c", command])
        .current_dir(ext_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&input);
    }
    let stdout = child.stdout.take().ok_or_else(|| "missing stdout".to_string())?;
    let stderr = child.stderr.take().ok_or_else(|| "missing stderr".to_string())?;
    let out_handle = std::thread::spawn(move || read_bounded(stdout, max_bytes));
    let err_handle = std::thread::spawn(move || read_bounded(stderr, 4096));
    let status = wait_with_timeout(&mut child, Duration::from_millis(timeout_ms))?;
    let out_bytes = out_handle
        .join()
        .map_err(|_| "stdout reader thread panicked".to_string())??;
    let err_bytes = err_handle.join().ok().and_then(Result::ok).unwrap_or_default();
    if !status.success() {
        let err = String::from_utf8_lossy(&err_bytes);
        return Err(format!("exit {}: {}", status.code().unwrap_or(-1), err.trim()));
    }
    if out_bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out_bytes).map_err(|e| format!("invalid stdout JSON: {e}"))
}

const FILE_DROP_MAX_AGE: Duration = Duration::from_secs(300);

/// Reads an atomic file-drop agent observation from `<state_dir>/<ext_id>/<pane>.json`.
/// Rejects symlinks/FIFOs and drops stale files older than `FILE_DROP_MAX_AGE`.
pub fn read_file_drop(state_dir: &Path, ext_id: &str, pane: &str) -> Option<Observation> {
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
    if meta
        .modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age > FILE_DROP_MAX_AGE)
    {
        return None;
    }
    let file = std::fs::File::open(&path).ok()?;
    let bytes = read_bounded(file, 64 * 1024).ok()?;
    serde_json::from_slice(&bytes).ok()
}
