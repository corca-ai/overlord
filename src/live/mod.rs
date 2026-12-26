//! Demand-only HTTP/2 SSE (through Tailscale Serve) backed by tmux control mode.
//! No screen polling or persistent observer when nobody is watching. One bounded
//! worker/control client per viewer; only changed snapshots, at most 20 fps, or as few
//! as the viewer asks for while nobody types.

mod control;
mod copied;
mod frame;
mod sse;

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use tiny_http::Request;

use crate::{procs, tmux};
use control::{Control, Kind, Parser, dirty_event, output_of};
use copied::{Osc52, changed_buffer, read_buffer};

use frame::{Frame, Look, ScreenEvent};

pub use control::{close, expect_copy, invalidate};
pub(crate) use sse::Sse;

const FRAME: Duration = Duration::from_millis(50);
const SLOWEST_FRAME: Duration = Duration::from_secs(1);
/// After input the screen follows at full speed for this long, whatever the viewer's pace.
const ANSWERING: Duration = Duration::from_secs(1);
/// How soon it is looked at again after a look that came before the answer.
const LOOK_AGAIN: Duration = Duration::from_millis(15);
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

/// How a viewer wants its screens.
#[derive(Clone, Copy)]
pub struct Manner {
    pace: Duration,
    by_lines: bool,
}

impl Manner {
    pub fn asked(pace_ms: Option<&str>, by_lines: bool) -> Self {
        Self {
            pace: pace(pace_ms),
            by_lines,
        }
    }
}

/// The least time between two screens while the pane keeps changing by itself, from a
/// request in milliseconds. A phone asks for fewer screens than a desktop.
fn pace(asked: Option<&str>) -> Duration {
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

    /// Takes the place of a viewer whose connection is dead. That is seen only in writing to
    /// it, and not by the first time.
    pub fn reclaim() -> Option<Self> {
        (0..6).find_map(|_| {
            control::probe();
            std::thread::sleep(Duration::from_millis(40));
            Self::acquire()
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        VIEWERS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn serve(req: Request, origin: Option<String>, target: Target, manner: Manner, _slot: Slot) {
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
    if let Err(e) = watch(control, &target, manner, &mut out) {
        // Named fault (not EventSource's transport error), so the browser can
        // fall back instead of reconnecting in a hot loop to a missing pane.
        let _ = out.event("fault", &json!({"error": e.to_string()}));
    }
    out.finish();
}

struct FrameState {
    parser: Parser,
    info: tmux::ScreenInfo,
    previous: Option<Frame>,
    /// The viewer puts a screen together from the lines that changed.
    by_lines: bool,
    /// The last look found the screen as it was, and nothing was sent.
    unchanged: bool,
    osc52: Osc52,
}

impl FrameState {
    fn new(by_lines: bool) -> Self {
        Self {
            parser: Parser::new(),
            info: tmux::ScreenInfo::default(),
            previous: None,
            by_lines,
            unchanged: false,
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
        let frame = Frame {
            text: body,
            look: Look {
                width: i.width,
                height: i.height,
                mouse: i.mouse,
                mode: i.mode.clone(),
                cursor: i.cursor,
            },
        };
        self.unchanged = self.previous.as_ref() == Some(&frame);
        if self.unchanged {
            return Ok(());
        }
        let last = self.previous.as_ref().filter(|_| self.by_lines);
        out.event("screen", &ScreenEvent::new(&target.pane, &frame, last))?;
        self.previous = Some(frame);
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
                let info = info_here(&body, &target.session)?;
                self.info = tmux::ScreenInfo::parse(info).map_err(io::Error::other)?;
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

/// What is known of the pane, as long as it is in the session: tmux tells its client nothing
/// of what goes on in another one. A window in several sessions may be named by any of them.
fn info_here<'a>(answer: &'a str, session: &str) -> io::Result<&'a str> {
    let mut parts = answer.splitn(3, '|');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(now), Some(linked), Some(info)) if now == session || linked != "0" => Ok(info),
        _ => Err(io::Error::other("pane moved to another session")),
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

    /// A look for the answer to a key came before the program had written it, and does not count
    /// as a frame: the answer would wait for the next one.
    fn looked_early(&mut self) {
        if self.last_request < self.answering_until {
            self.last_request -= FRAME - LOOK_AGAIN;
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

fn watch(mut c: Control, target: &Target, manner: Manner, out: &mut Sse) -> io::Result<()> {
    let mut state = FrameState::new(manner.by_lines);
    let mut sched = WatchSchedule::new(Instant::now(), manner.pace);
    loop {
        let until = sched.step(&mut c, &mut state, target, out)?;
        let (lines, invalidated) = c.read_lines(until.saturating_duration_since(Instant::now()))?;
        if std::mem::take(&mut c.probed) {
            sched.ping = Instant::now();
        }
        let changed = state.process_lines(&mut c, target, out, lines)?;
        if std::mem::take(&mut state.unchanged) {
            sched.looked_early();
        }
        if changed || invalidated {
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

    fn a_target() -> Target {
        Target {
            pane: "%1".into(),
            session: "$1".into(),
            pid: 1,
            started: 1,
        }
    }

    #[test]
    fn screen_chunk_preserves_wire_format_and_suppresses_duplicates() {
        let mut state = FrameState::new(true);
        state.info.width = 80;
        state.info.height = 24;
        let mut out = Sse::from_writer(Box::new(io::sink())).unwrap();
        let text = "한글\n\x1b[0m\"";
        state.emit_screen(&a_target(), &mut out, text.into()).unwrap();
        assert_eq!(
            screen_data(&out.buf),
            json!({
                "pane": "%1", "text": text, "width": 80, "height": 24, "mouse": false,
                "mode": "", "cursor": {"x":0,"y":0,"visible":false}, "ansi": true
            })
        );
        out.buf.clear();
        state.emit_screen(&a_target(), &mut out, text.into()).unwrap();
        assert!(out.buf.is_empty());
    }

    #[test]
    fn only_a_viewer_that_asks_gets_the_changed_lines_and_a_new_size_is_sent_whole() {
        for by_lines in [true, false] {
            let mut out = Sse::from_writer(Box::new(io::sink())).unwrap();
            let mut state = FrameState::new(by_lines);
            let mut sent = |width, text: &str| {
                state.info.width = width;
                out.buf.clear();
                state.emit_screen(&a_target(), &mut out, text.into()).unwrap();
                screen_data(&out.buf)
            };
            assert_eq!(sent(80, "a\nb")["text"], "a\nb");
            let next = sent(80, "a\nx");
            if by_lines {
                assert_eq!((&next["head"], &next["tail"]), (&json!(1), &json!(0)));
                assert_eq!((&next["lines"], &next["text"]), (&json!(["x"]), &json!(null)));
            } else {
                assert_eq!((&next["text"], &next["lines"]), (&json!("a\nx"), &json!(null)));
            }
            assert_eq!(sent(90, "a\ny")["text"], "a\ny");
        }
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
    fn what_a_hook_of_the_user_answers_is_no_answer_to_us() {
        let mut p = Parser::new();
        p.pending.push_back(Kind::Size);
        p.line("%begin 1 1 0").unwrap();
        assert!(
            p.line("%end 1 1 0")
                .unwrap()
                .is_some_and(|(kind, _)| matches!(kind, Kind::Attach))
        );
        for end in ["%end 1 2 0", "%error 1 2 0"] {
            p.line("%begin 1 2 0").unwrap();
            p.line("from a hook").unwrap();
            assert!(p.line(end).unwrap().is_none());
        }
        p.line("%begin 1 3 1").unwrap();
        p.line("80 24").unwrap();
        let (kind, body) = p.line("%end 1 3 1").unwrap().unwrap();
        assert!(matches!(kind, Kind::Size) && body == "80 24");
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
        sched.looked_early();
        sched.changed(start + ms(21), false);
        assert_eq!(sched.capture_at(), Some(start + ms(29)), "the echo of a slower program");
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
