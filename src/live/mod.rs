//! Demand-only HTTP/2 SSE (through Tailscale Serve) backed by tmux control mode.
//! No screen polling or persistent observer when nobody is watching. One bounded
//! worker/control client per viewer; only changed snapshots, at most 20 fps.

mod control;
mod copied;

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use serde_json::json;
use tiny_http::Request;

use crate::{gzip, procs, tmux};
use control::{Control, Kind, Parser, dirty_event, output_of};
use copied::{Osc52, changed_buffer, read_buffer};

pub use control::{close, expect_copy, invalidate};

const FRAME: Duration = Duration::from_millis(50);
const SETTLE: Duration = Duration::from_millis(8);
const MAX_SETTLE: Duration = Duration::from_millis(32);
const HEARTBEAT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_VIEWERS: usize = 8;
const WRITE_QUEUE: usize = 4;
static VIEWERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
pub struct Target {
    pub pane: String,
    pub session: String,
    pub pid: i32,
    pub started: u64,
}

impl Target {
    pub(crate) fn alive(&self) -> bool {
        procs::bsd_info(self.pid).is_some_and(|p| p.start_secs == self.started)
    }
}

pub struct Slot;

impl Slot {
    pub fn acquire() -> Option<Self> {
        let mut n = VIEWERS.load(Ordering::SeqCst);
        while n < MAX_VIEWERS {
            match VIEWERS.compare_exchange_weak(n, n + 1, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return Some(Self),
                Err(cur) => n = cur,
            }
        }
        None
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        VIEWERS.fetch_sub(1, Ordering::SeqCst);
    }
}

// tiny_http's normal Response reader may buffer small chunks. Write and flush
// chunked HTTP/1.1 explicitly on loopback; Serve forwards SSE immediately over h2.
// Writes are decoupled onto a bounded writer thread so a stalled mobile client
// cannot block the live watcher, hold MAX_VIEWERS slots, or leak tmux -C children.
struct Sse {
    tx: SyncSender<Vec<u8>>,
    closed: Arc<AtomicBool>,
    buf: Vec<u8>,
    gzip: Option<gzip::Stream>,
}

impl Sse {
    fn from_writer(mut writer: Box<dyn Write + Send>) -> io::Result<Self> {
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

    fn open(req: Request, origin: Option<String>) -> io::Result<Self> {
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

    fn chunk(&mut self, data: &str) -> io::Result<()> {
        self.buf.clear();
        self.buf.extend_from_slice(data.as_bytes());
        self.send_buf()
    }

    fn event(&mut self, name: &str, data: &impl serde::Serialize) -> io::Result<()> {
        self.buf.clear();
        write!(self.buf, "event: {name}\ndata: ")?;
        serde_json::to_writer(&mut self.buf, data)?;
        self.buf.extend_from_slice(b"\n\n");
        self.send_buf()
    }

    fn finish(&mut self) {
        // A gzip stream without its trailer reads as a broken download.
        if let Some(rest) = self.gzip.take().and_then(|mut stream| stream.finish().ok()) {
            let _ = self.send_chunk(&rest);
        }
        let _ = self.tx.try_send(b"0\r\n\r\n".to_vec());
    }
}

pub fn serve(req: Request, origin: Option<String>, target: Target, _slot: Slot) {
    let Ok(mut out) = Sse::open(req, origin) else { return };
    let Ok(viewer) = crate::viewport::Viewer::new(&target) else {
        return;
    };
    // Register the control client and wake pipe before advertising the viewer token,
    // so an immediate client close cannot miss signals() and hold a slot until heartbeat.
    let control = match Control::open(&target, &viewer.0) {
        Ok(c) => c,
        Err(e) => {
            let _ = out.event("fault", &json!({"error": e.to_string()}));
            out.finish();
            return;
        }
    };
    if out.event("viewer", &json!({"viewer": viewer.0})).is_err() {
        return;
    }
    if let Err(e) = watch(control, &target, &mut out) {
        // Named fault (not EventSource's transport error), so the browser can
        // fall back instead of reconnecting in a hot loop to a missing pane.
        let _ = out.event("fault", &json!({"error": e.to_string()}));
    }
    out.finish();
}

#[derive(serde::Serialize)]
struct ScreenEvent<'a> {
    pane: &'a str,
    #[serde(flatten)]
    snapshot: &'a FrameSnapshot,
    ansi: bool,
}

#[derive(PartialEq, Eq, serde::Serialize)]
struct FrameSnapshot {
    text: String,
    width: u32,
    height: u32,
    mouse: bool,
    mode: String,
    cursor: tmux::Cursor,
}

struct FrameState {
    parser: Parser,
    info: tmux::ScreenInfo,
    previous: Option<FrameSnapshot>,
    osc52: Osc52,
}

impl FrameState {
    fn new() -> Self {
        Self {
            parser: Parser::new(),
            info: tmux::ScreenInfo::default(),
            previous: None,
            osc52: Osc52::default(),
        }
    }

    fn process_lines(
        &mut self,
        c: &mut Control,
        target: &Target,
        out: &mut Sse,
        lines: Vec<String>,
    ) -> io::Result<bool> {
        let mut became_dirty = false;
        for line in lines {
            if self.parser.block.is_none() && !line.starts_with("%begin ") {
                if line.starts_with("%exit") {
                    return Err(io::Error::other("tmux session ended"));
                }
                became_dirty |= dirty_event(&line, &target.pane);
                if let Some(text) = self.copied(c, target, &line) {
                    out.event("copy", &json!({ "text": text }))?;
                }
            }
            if let Some(response) = self.parser.line(&line)? {
                self.handle_response(c, target, out, response)?;
            }
        }
        Ok(became_dirty)
    }

    fn copied(&mut self, c: &Control, target: &Target, line: &str) -> Option<String> {
        if let Some(data) = output_of(line, &target.pane) {
            return self.osc52.feed(data).filter(|_| c.copy_expected());
        }
        changed_buffer(line).filter(|_| c.copy_expected()).and_then(read_buffer)
    }

    fn emit_screen(&mut self, target: &Target, out: &mut Sse, body: String) -> io::Result<()> {
        let i = &self.info;
        let snap = FrameSnapshot {
            text: body,
            width: i.width,
            height: i.height,
            mouse: i.mouse,
            mode: i.mode.clone(),
            cursor: i.cursor,
        };
        if self.previous.as_ref() == Some(&snap) {
            return Ok(());
        }
        out.event(
            "screen",
            &ScreenEvent {
                pane: &target.pane,
                snapshot: &snap,
                ansi: true,
            },
        )?;
        self.previous = Some(snap);
        Ok(())
    }

    fn handle_response(
        &mut self,
        c: &mut Control,
        target: &Target,
        out: &mut Sse,
        (kind, body): (Kind, String),
    ) -> io::Result<()> {
        match kind {
            Kind::Attach => {}
            Kind::Size => {
                self.info = tmux::ScreenInfo::parse(&body).map_err(io::Error::other)?;
                if self.info.width == 0 || self.info.height == 0 {
                    return Err(io::Error::other("invalid pane size"));
                }
                if self.info.scroll > 0 {
                    c.screen(&target.pane, &self.info)?;
                    self.parser.pending.push_back(Kind::ScrolledScreen);
                }
            }
            Kind::Screen if self.info.scroll > 0 => {}
            Kind::Screen | Kind::ScrolledScreen => self.emit_screen(target, out, body)?,
        }
        Ok(())
    }
}

struct WatchSchedule {
    dirty_first: Option<Instant>,
    dirty_last: Instant,
    last_request: Instant,
    deadline: Instant,
    ping: Instant,
}

impl WatchSchedule {
    fn new(start: Instant) -> Self {
        Self {
            dirty_first: Some(start - MAX_SETTLE),
            dirty_last: start - SETTLE,
            last_request: start - FRAME,
            deadline: start + COMMAND_TIMEOUT,
            ping: start + HEARTBEAT,
        }
    }

    fn capture_at(&self) -> Option<Instant> {
        self.dirty_first.map(|first| {
            let settled = (self.dirty_last + SETTLE).min(first + MAX_SETTLE);
            (self.last_request + FRAME).max(settled)
        })
    }

    fn step(&mut self, c: &mut Control, state: &mut FrameState, target: &Target, out: &mut Sse) -> io::Result<Instant> {
        let now = Instant::now();
        if now >= self.ping {
            if !target.alive() {
                return Err(io::Error::other("pane ended"));
            }
            out.event("ping", &json!({}))?;
            self.ping = now + HEARTBEAT;
        }
        let capture_at = self.capture_at();
        if state.parser.pending.is_empty() && capture_at.is_some_and(|at| now >= at) {
            if !target.alive() {
                return Err(io::Error::other("pane ended"));
            }
            c.capture(&target.pane)?;
            state.parser.pending.extend([Kind::Size, Kind::Screen]);
            self.dirty_first = None;
            self.last_request = now;
            self.deadline = now + COMMAND_TIMEOUT;
        }
        if !state.parser.pending.is_empty() && now >= self.deadline {
            return Err(io::Error::other("tmux response timeout"));
        }
        Ok(if !state.parser.pending.is_empty() {
            self.ping.min(self.deadline)
        } else {
            capture_at.map_or(self.ping, |at| self.ping.min(at))
        })
    }
}

fn watch(mut c: Control, target: &Target, out: &mut Sse) -> io::Result<()> {
    let mut state = FrameState::new();
    let mut sched = WatchSchedule::new(Instant::now());
    loop {
        let until = sched.step(&mut c, &mut state, target, out)?;
        let (lines, invalidated) = c.read_lines(until.saturating_duration_since(Instant::now()))?;
        if state.process_lines(&mut c, target, out, lines)? || invalidated {
            let t = Instant::now();
            sched.dirty_first.get_or_insert(t);
            // User input / scroll invalidation skips the settle window for snappier echo.
            sched.dirty_last = if invalidated { t - SETTLE } else { t };
        }
    }
}

pub fn valid_id(id: &str, prefix: char) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod stream_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn screen_data(bytes: &[u8]) -> serde_json::Value {
        let wire = std::str::from_utf8(bytes).unwrap();
        let data = wire
            .strip_prefix("event: screen\ndata: ")
            .unwrap()
            .strip_suffix("\n\n")
            .unwrap();
        serde_json::from_str(data).unwrap()
    }

    #[test]
    fn screen_chunk_preserves_wire_format_and_suppresses_duplicates() {
        let mut state = FrameState::new();
        state.info.width = 80;
        state.info.height = 24;
        let target = Target {
            pane: "%1".into(),
            session: "$1".into(),
            pid: 1,
            started: 1,
        };
        let mut out = Sse::from_writer(Box::new(io::sink())).unwrap();
        let text = "한글\n\x1b[0m\"";
        state.emit_screen(&target, &mut out, text.into()).unwrap();
        assert_eq!(
            screen_data(&out.buf),
            json!({
                "pane": "%1", "text": text, "width": 80, "height": 24, "mouse": false,
                "mode": "", "cursor": {"x":0,"y":0,"visible":false}, "ansi": true
            })
        );
        out.buf.clear();
        state.emit_screen(&target, &mut out, text.into()).unwrap();
        assert!(out.buf.is_empty());
    }

    #[test]
    fn literal_capture_blocks() {
        let mut p = Parser::new();
        assert!(p.line("%begin 123 1 0").unwrap().is_none());
        p.line("%output %0 not a notification").unwrap();
        p.line("%end 123 99 0").unwrap();
        let (_, body) = p.line("%end 123 1 0").unwrap().unwrap();
        assert_eq!(body, "%output %0 not a notification\n%end 123 99 0");
        assert!(p.pending.is_empty());
    }

    #[test]
    fn exact_pane_and_identifiers() {
        assert!(dirty_event("%output %1 bytes", "%1"));
        assert!(!dirty_event("%output %10 bytes", "%1"));
        assert!(dirty_event("%layout-change @1 stuff", "%1"));
        assert!(valid_id("%123", '%'));
        assert!(!valid_id("%1; kill-server", '%'));
        assert!(!valid_id("$", '$'));
    }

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
