//! One server-sent event stream, written by a thread of its own.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

use tiny_http::Request;

use crate::gzip;

const WRITE_QUEUE: usize = 4;

// tiny_http's normal Response reader may buffer small chunks. Write and flush
// chunked HTTP/1.1 explicitly on loopback; Serve forwards SSE immediately over h2.
// Writes are decoupled onto a bounded writer thread so a stalled mobile client
// cannot block the live watcher, hold MAX_VIEWERS slots, or leak tmux -C children.
pub(crate) struct Sse {
    tx: SyncSender<Vec<u8>>,
    closed: Arc<AtomicBool>,
    pub(super) buf: Vec<u8>,
    gzip: Option<gzip::Stream>,
}

impl Sse {
    pub(crate) fn from_writer(mut writer: Box<dyn Write + Send>) -> io::Result<Self> {
        let (tx, rx) = sync_channel::<Vec<u8>>(WRITE_QUEUE);
        let closed = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&closed);
        std::thread::Builder::new()
            .name("sse-writer".into())
            .stack_size(128 * 1024)
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    if writer.write_all(&frame).is_err() || writer.flush().is_err() {
                        flag.store(true, Ordering::Release);
                        break;
                    }
                }
            })?;
        Ok(Self {
            tx,
            closed,
            buf: Vec::with_capacity(4096),
            gzip: None,
        })
    }

    fn send(&self, wire: Vec<u8>) -> io::Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "sse writer closed"));
        }
        match self.tx.try_send(wire) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(io::Error::new(io::ErrorKind::TimedOut, "sse client stalled")),
            Err(TrySendError::Disconnected(_)) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "sse writer closed")),
        }
    }

    pub(crate) fn open(req: Request, origin: Option<String>) -> io::Result<Self> {
        let gzip = gzip::accepted(&req);
        let mut out = Self::from_writer(req.into_writer())?;
        let mut head = Vec::with_capacity(512);
        write!(
            head,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store, no-transform\r\nX-Accel-Buffering: no\r\nTransfer-Encoding: chunked\r\nConnection: close\r\nVary: Origin, Accept-Encoding\r\n"
        )?;
        if let Some(origin) = origin {
            write!(head, "Access-Control-Allow-Origin: {origin}\r\n")?;
        }
        if gzip {
            write!(head, "Content-Encoding: gzip\r\n")?;
            out.gzip = Some(gzip::Stream::new());
        }
        write!(head, "\r\n")?;
        out.send(head)?;
        out.chunk(": connected\n\n")?;
        Ok(out)
    }

    fn send_chunk(&self, data: &[u8]) -> io::Result<()> {
        let mut wire = Vec::with_capacity(data.len() + 16);
        write!(wire, "{:x}\r\n", data.len())?;
        wire.extend_from_slice(data);
        wire.extend_from_slice(b"\r\n");
        self.send(wire)
    }

    fn send_buf(&mut self) -> io::Result<()> {
        match &mut self.gzip {
            Some(stream) => {
                let packed = stream.frame(&self.buf)?;
                self.send_chunk(&packed)
            }
            None => self.send_chunk(&self.buf),
        }
    }

    pub(crate) fn chunk(&mut self, data: &str) -> io::Result<()> {
        self.buf.clear();
        self.buf.extend_from_slice(data.as_bytes());
        self.send_buf()
    }

    pub(crate) fn event(&mut self, name: &str, data: &impl serde::Serialize) -> io::Result<()> {
        self.buf.clear();
        write!(self.buf, "event: {name}\ndata: ")?;
        serde_json::to_writer(&mut self.buf, data)?;
        self.buf.extend_from_slice(b"\n\n");
        self.send_buf()
    }

    pub(super) fn finish(&mut self) {
        // A gzip stream without its trailer reads as a broken download.
        if let Some(rest) = self.gzip.take().and_then(|mut stream| stream.finish().ok()) {
            let _ = self.send_chunk(&rest);
        }
        let _ = self.tx.try_send(b"0\r\n\r\n".to_vec());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stalled {
        entered: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
        release: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    }

    impl Write for Stalled {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            *self.entered.0.lock().unwrap() = true;
            self.entered.1.notify_all();
            let mut released = self.release.0.lock().unwrap();
            while !*released {
                released = self.release.1.wait(released).unwrap();
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn stalled_writer_returns_timed_out_instead_of_blocking() {
        let entered = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let release = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let writer = Stalled {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
        };
        let mut out = Sse::from_writer(Box::new(writer)).unwrap();
        out.chunk("first").unwrap();
        let mut guard = entered.0.lock().unwrap();
        while !*guard {
            guard = entered.1.wait(guard).unwrap();
        }
        drop(guard);
        for _ in 0..WRITE_QUEUE {
            out.chunk("queued").unwrap();
        }
        assert_eq!(out.chunk("overflow").unwrap_err().kind(), io::ErrorKind::TimedOut);
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
    }
}
