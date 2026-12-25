//! Demand-only HTTP/2 SSE (through Tailscale Serve) backed by tmux control mode.
//! No screen polling or persistent observer when nobody is watching. One bounded
//! worker/control client per viewer; only changed snapshots, at most 20 fps, or as few
//! as the viewer asks for while nobody types.

mod control;
mod copied;
mod sse;

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use tiny_http::Request;

use crate::{procs, tmux};
use control::{Control, Kind, Parser, dirty_event, output_of};
use copied::{Osc52, changed_buffer, read_buffer};

pub use control::{close, expect_copy, invalidate};
pub(crate) use sse::Sse;

const FRAME: Duration = Duration::from_millis(50);
const SLOWEST_FRAME: Duration = Duration::from_secs(1);
/// After input the screen follows at full speed for this long, whatever the viewer's pace.
const ANSWERING: Duration = Duration::from_secs(1);
const SETTLE: Duration = Duration::from_millis(8);
const MAX_SETTLE: Duration = Duration::from_millis(32);
const HEARTBEAT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_VIEWERS: usize = 8;
static VIEWERS: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
pub struct Target {
    pub pane: String,
    pub session: String,
    pub pid: i32,
    pub started: u64,
}

/// The least time between two screens while the pane keeps changing by itself, from a
/// request in milliseconds. A phone asks for fewer screens than a desktop.
pub fn pace(asked: Option<&str>) -> Duration {
    asked
        .and_then(|ms| ms.parse().ok())
        .map_or(FRAME, |ms| Duration::from_millis(ms).clamp(FRAME, SLOWEST_FRAME))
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

pub fn serve(req: Request, origin: Option<String>, target: Target, pace: Duration, _slot: Slot) {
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
    if let Err(e) = watch(control, &target, pace, &mut out) {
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
    pace: Duration,
    answering_until: Instant,
    deadline: Instant,
    ping: Instant,
}

impl WatchSchedule {
    fn new(start: Instant, pace: Duration) -> Self {
        Self {
            pace,
            answering_until: start,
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
            let input_frame = (self.last_request + FRAME).max(settled);
            if input_frame < self.answering_until {
                input_frame
            } else {
                (self.last_request + self.pace).max(settled)
            }
        })
    }

    /// The pane changed at `now`, or `asked` says that its viewer has just sent it input.
    fn changed(&mut self, now: Instant, asked: bool) {
        self.dirty_first.get_or_insert(now);
        // User input / scroll invalidation skips the settle window for snappier echo.
        self.dirty_last = if asked { now - SETTLE } else { now };
        if asked {
            self.answering_until = now + ANSWERING;
        }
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

fn watch(mut c: Control, target: &Target, pace: Duration, out: &mut Sse) -> io::Result<()> {
    let mut state = FrameState::new();
    let mut sched = WatchSchedule::new(Instant::now(), pace);
    loop {
        let until = sched.step(&mut c, &mut state, target, out)?;
        let (lines, invalidated) = c.read_lines(until.saturating_duration_since(Instant::now()))?;
        if state.process_lines(&mut c, target, out, lines)? || invalidated {
            sched.changed(Instant::now(), invalidated);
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

    #[test]
    fn a_phone_gets_fewer_screens_except_while_it_types() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut sched = WatchSchedule::new(start, pace(Some("150")));
        sched.dirty_first = None;
        sched.last_request = start;
        sched.changed(start + ms(10), false);
        assert_eq!(sched.capture_at(), Some(start + ms(150)), "output that goes on");
        sched.changed(start + ms(20), true);
        assert_eq!(sched.capture_at(), Some(start + FRAME), "an echo");
        sched.last_request = start + ms(2000);
        assert_eq!(sched.capture_at(), Some(start + ms(2150)), "long after the input");
        sched.dirty_first = None;
        sched.changed(start + ms(9000), false);
        assert_eq!(
            sched.capture_at(),
            Some(start + ms(9000) + SETTLE),
            "output after a rest"
        );
    }

    #[test]
    fn a_pace_stays_within_reason() {
        for (asked, ms) in [
            (None, 50),
            (Some("x"), 50),
            (Some("0"), 50),
            (Some("150"), 150),
            (Some("99999"), 1000),
        ] {
            assert_eq!(pace(asked), Duration::from_millis(ms), "{asked:?}");
        }
    }
}
