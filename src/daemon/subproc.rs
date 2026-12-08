//! Subprocess execution with bounded wall-clock wait and pipe draining.

use std::io::Read;
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One pipe of a child process, read on its own thread: a child blocked on a full
/// pipe never exits. The bytes are shared as they arrive, so they survive a reader
/// that never ends because a descendant kept the pipe open.
struct Drain {
    bytes: Arc<Mutex<Vec<u8>>>,
    finished: std::sync::mpsc::Receiver<()>,
}

impl Drain {
    fn start(pipe: Option<impl Read + Send + 'static>) -> std::io::Result<Self> {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (done, finished) = std::sync::mpsc::channel();
        let (sink, mut pipe) = (bytes.clone(), pipe);
        std::thread::Builder::new().name("drain".into()).spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Some(pipe) = pipe.as_mut() {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => sink
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .extend_from_slice(&chunk[..n]),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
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

/// Kill through the handle (never a raw PID) and reap before reporting.
fn abandon_child(mut child: Child, error: std::io::Error) -> std::io::Result<Output> {
    let _ = child.kill();
    let _ = child.wait();
    Err(error)
}

fn wait_until(child: &mut Child, deadline: Instant) -> std::io::Result<std::process::ExitStatus> {
    loop {
        match child.try_wait()? {
            Some(status) => return Ok(status),
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            None => return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out")),
        }
    }
}

/// `Command::output` with a deadline: a CLI that never returns must not hold a
/// request worker or the quota collector forever.
pub(crate) fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<Output> {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stdout = match Drain::start(child.stdout.take()) {
        Ok(drain) => drain,
        Err(e) => return abandon_child(child, e),
    };
    let stderr = match Drain::start(child.stderr.take()) {
        Ok(drain) => drain,
        Err(e) => return abandon_child(child, e),
    };
    let status = match wait_until(&mut child, Instant::now() + limit) {
        Ok(status) => status,
        Err(e) => return abandon_child(child, e),
    };
    Ok(Output {
        status,
        stdout: stdout.collect(),
        stderr: stderr.collect(),
    })
}
