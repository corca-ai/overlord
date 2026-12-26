//! Subprocess execution with bounded wall-clock wait and pipe draining.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// No answer is longer, and one that is, such as the diff of a huge file, is not kept whole.
const MAX_OUTPUT: usize = 32 * 1024 * 1024;

type PipeSignal = Arc<(Mutex<usize>, Condvar)>;

/// One pipe of a child process, read on its own thread: a child blocked on a full
/// pipe never exits. The bytes are shared as they arrive, so they survive a reader
/// that never ends because a descendant kept the pipe open.
struct Drain {
    bytes: Arc<Mutex<Vec<u8>>>,
    finished: std::sync::mpsc::Receiver<()>,
}

impl Drain {
    fn start(pipe: Option<impl Read + Send + 'static>, signal: PipeSignal) -> std::io::Result<Self> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (done, finished) = std::sync::mpsc::channel();
        let (sink, mut pipe) = (bytes.clone(), pipe);
        std::thread::Builder::new()
            .name("drain".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut chunk = [0u8; 8192];
                while let Some(pipe) = pipe.as_mut() {
                    match pipe.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            let mut kept = sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            kept.extend_from_slice(&chunk[..n]);
                            // The child is stopped by the pipe that closes.
                            if kept.len() > MAX_OUTPUT {
                                break;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
                drop(pipe);
                let (lock, cvar) = &*signal;
                let mut open = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *open = open.saturating_sub(1);
                cvar.notify_all();
                let _ = done.send(());
            })?;
        Ok(Self { bytes, finished })
    }

    /// What was read, waiting only briefly for a reader that has not reached the end.
    fn collect(self) -> Vec<u8> {
        let _ = self.finished.recv_timeout(Duration::from_millis(500));
        std::mem::take(&mut *self.bytes.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

/// What the child started goes with it, such as a helper of git that hangs.
fn abandon_child(mut child: Child, error: std::io::Error) -> std::io::Result<Output> {
    overlord_core::kill_process_group(&mut child);
    Err(error)
}

/// Waits for a pipe to close, or for as long as said. Tells whether all are closed.
fn wait_for_pipes(signal: &PipeSignal, limit: Duration) -> bool {
    let (lock, cvar) = &**signal;
    let open = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if *open == 0 {
        drop(open);
        std::thread::sleep(limit);
        return true;
    }
    let (open, _) = cvar
        .wait_timeout(open, limit)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *open == 0
}

fn wait_until(child: &mut Child, signal: &PipeSignal, deadline: Instant) -> std::io::Result<std::process::ExitStatus> {
    const LONGEST: Duration = Duration::from_millis(150);
    let mut step = Duration::from_millis(10);
    let mut closed = false;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out"));
        }
        let was_closed = std::mem::replace(&mut closed, wait_for_pipes(signal, step.min(deadline - now)));
        // Once its pipes are closed it is about to end.
        step = if closed && !was_closed {
            Duration::from_micros(200)
        } else {
            (step * 2).min(LONGEST)
        };
    }
}

/// `Command::output` with a deadline: a CLI that never returns must not hold a
/// request worker or the quota collector forever.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<Output> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let signal: PipeSignal = Arc::new((Mutex::new(2), Condvar::new()));
    let stdout = match Drain::start(child.stdout.take(), signal.clone()) {
        Ok(drain) => drain,
        Err(e) => return abandon_child(child, e),
    };
    let stderr = match Drain::start(child.stderr.take(), signal.clone()) {
        Ok(drain) => drain,
        Err(e) => return abandon_child(child, e),
    };
    let status = match wait_until(&mut child, &signal, Instant::now() + limit) {
        Ok(status) => status,
        Err(e) => return abandon_child(child, e),
    };
    Ok(Output {
        status,
        stdout: stdout.collect(),
        stderr: stderr.collect(),
    })
}
