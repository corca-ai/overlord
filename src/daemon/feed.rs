//! The session list, sent to open dashboards when it changes (`/api/sessions/live`).
//!
//! One thread looks for all of them, and sleeps while there are none. It looks again when an
//! agent's files change, and now and then for what no file tells. A dashboard renews its
//! stream now and then (`/api/sessions/keep`): that tells it that the host is still there, and
//! tells the host that somebody still looks, so neither side has to send anything else.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use super::Http;
use super::http_util::{Resp, err, json_resp, query};
use crate::file_state::{Watch, title_state_word};
use crate::fs_util::lock;
use crate::live::Sse;
use crate::lookers::{self, Looker};
use crate::tmux;

/// How long a dashboard counts as looking after it last said so. It says so every 30 s.
const LEASE: Duration = Duration::from_secs(45);
/// How often a host is looked at while nothing happens there, however often a dashboard asks.
const QUIET: Duration = Duration::from_secs(10);
/// How often the agents' files are checked for a change, and half as often the panes.
const TICK: Duration = Duration::from_millis(500);
const DEFAULT_EVERY: u64 = 5000;
/// A dashboard that asks less often than this is not watched closely enough to hurry for.
const CLOSELY: Duration = Duration::from_secs(10);
const MAX_VIEWERS: usize = 32;

/// What a dashboard is told of this host.
#[derive(PartialEq, Serialize)]
struct Listing {
    sessions: Vec<Value>,
    /// Messages kept for agents that have ended.
    held: Vec<Value>,
}

/// What a dashboard says of itself, as it opens its stream and as it renews it.
pub(super) struct Asked {
    viewer: String,
    /// The least time between two looks at the sessions.
    every: Duration,
    /// A person is at this dashboard, so Web Push need not call them.
    active: bool,
    /// How long ago that person last did something there, in milliseconds.
    idle: u64,
    close: bool,
}

impl Asked {
    pub(super) fn parse(url: &str) -> Self {
        let q: HashMap<String, String> = query(url);
        let flag = |name: &str| q.get(name).is_some_and(|v| v == "1");
        let every = q.get("every").and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_EVERY);
        Self {
            viewer: q.get("viewer").cloned().unwrap_or_default(),
            every: Duration::from_millis(every.clamp(2000, 60_000)),
            active: flag("active"),
            idle: q.get("idle").and_then(|v| v.parse().ok()).unwrap_or(0),
            close: flag("close"),
        }
    }
}

struct Viewer {
    id: String,
    out: Sse,
    every: Duration,
    active: bool,
    renewed: Instant,
    looked: Instant,
    due: Instant,
    sent: Option<Arc<Listing>>,
}

#[derive(Default)]
pub(super) struct Feed {
    viewers: Mutex<Vec<Viewer>>,
    wake: Condvar,
    watch: Mutex<Watch>,
    panes: Mutex<Panes>,
}

/// What the panes look like without reading any file: which there are, where they are, and
/// the state in Codex's title.
#[derive(Default)]
struct Panes {
    seen: Option<u64>,
    skip: bool,
}

impl Panes {
    /// Looks at every second call.
    fn changed(&mut self) -> bool {
        self.skip = !self.skip;
        if self.skip {
            return false;
        }
        let Some(panes) = tmux::glance() else { return false };
        self.is_new(&panes)
    }

    fn is_new(&mut self, panes: &[tmux::Pane]) -> bool {
        let mut hash = DefaultHasher::new();
        for p in panes {
            (
                &p.id, p.pid, &p.session, &p.window, &p.pane, &p.path, p.bell, p.labelled,
            )
                .hash(&mut hash);
            title_state_word(&p.title).hash(&mut hash);
        }
        let now = hash.finish();
        self.seen.replace(now).is_some_and(|before| before != now)
    }
}

/// Something changed: whoever watches closely is told once `gap` has passed since the last look.
fn hurry(viewers: &mut [Viewer], gap: Duration) {
    for viewer in viewers.iter_mut().filter(|v| v.every <= CLOSELY) {
        viewer.due = viewer.due.min(viewer.looked + gap);
    }
}

impl Feed {
    pub(super) fn admit(&self, asked: Asked) -> Result<Asked, Resp> {
        if asked.viewer.len() != 32 || !asked.viewer.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(err(400, "invalid viewer"));
        }
        if lock(&self.viewers).len() >= MAX_VIEWERS {
            return Err(err(429, "too many dashboards"));
        }
        Ok(asked)
    }

    pub(super) fn join(&self, asked: Asked, out: io::Result<Sse>) {
        let Ok(out) = out else { return };
        if asked.active {
            crate::push::note_client_active(asked.idle);
        }
        let now = Instant::now();
        let mut viewers = lock(&self.viewers);
        viewers.retain(|v| v.id != asked.viewer);
        viewers.push(Viewer {
            id: asked.viewer,
            out,
            every: asked.every,
            active: asked.active,
            renewed: now,
            looked: now,
            due: now,
            sent: None,
        });
        self.wake.notify_one();
    }

    /// Whether the stream is still there, now for another while.
    fn renew(&self, asked: &Asked, now: Instant) -> bool {
        let mut viewers = lock(&self.viewers);
        // Whoever was looking until now has seen what came before.
        if viewers.iter().any(|v| v.id == asked.viewer && v.active) {
            crate::push::note_client_there(asked.idle);
        }
        if asked.close {
            viewers.retain(|v| v.id != asked.viewer);
            return true;
        }
        let Some(viewer) = viewers.iter_mut().find(|v| v.id == asked.viewer) else {
            return false;
        };
        // Whoever wants to know sooner than before has just started to look.
        if asked.every < viewer.every {
            viewer.due = now;
            self.wake.notify_one();
        }
        viewer.every = asked.every;
        viewer.active = asked.active;
        viewer.renewed = now;
        true
    }

    fn check(&self, viewers: &mut [Viewer]) {
        if let Some(gap) = lock(&self.watch).changed() {
            hurry(viewers, gap);
        }
        if lock(&self.panes).changed() | crate::ext::agent::take_news() {
            hurry(viewers, TICK);
        }
    }

    /// Returns once a dashboard is due to be told, and says whether a person is at one.
    fn wait(&self) -> bool {
        let mut viewers = lock(&self.viewers);
        loop {
            let now = Instant::now();
            viewers.retain(|v| now.saturating_duration_since(v.renewed) < LEASE);
            let closely = viewers.iter().any(|v| v.every <= CLOSELY);
            if closely {
                self.check(&mut viewers);
            }
            let Some(due) = viewers.iter().map(|v| v.due).min() else {
                lookers::end(Looker::Dashboards);
                viewers = self.wake.wait(viewers).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let active = viewers.iter().any(|v| v.active);
            if due <= now {
                return active;
            }
            // They are there also while there is nothing to tell them.
            if active {
                crate::push::note_client_assumed();
            }
            let nap = if closely { TICK } else { QUIET };
            let sleep = self.wake.wait_timeout(viewers, (due - now).min(nap));
            viewers = sleep.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn publish(&self, host: &str, listing: &Arc<Listing>, now: Instant) {
        #[derive(Serialize)]
        struct List<'a> {
            host: &'a str,
            #[serde(flatten)]
            listing: &'a Listing,
        }
        lock(&self.viewers).retain_mut(|v| {
            if v.due > now {
                return true;
            }
            v.looked = now;
            if v.sent.as_ref() == Some(listing) {
                v.due = now + v.every.max(QUIET);
                return true;
            }
            // One change often brings another, such as the mark of an answer nobody has seen.
            v.due = now + v.every;
            v.sent = Some(Arc::clone(listing));
            // A repeated list costs next to nothing: the stream is packed as a whole.
            let list = List { host, listing };
            v.out.event("sessions", &list).is_ok()
        });
    }
}

impl Http {
    /// One look at the sessions for everyone who is due.
    pub(super) fn feed_once(&self) {
        if self.feed.wait() {
            crate::push::note_client_assumed();
        }
        lookers::begin(Looker::Dashboards);
        crate::quota::touch();
        // What was found a moment ago may be from before the change.
        self.invalidate_scan();
        let listing = Arc::new(Listing {
            sessions: self.local_session_values(),
            held: self.inboxes.held(),
        });
        lock(&self.feed.watch).set(self.watched_files());
        self.feed.publish(&self.cfg.name, &listing, Instant::now());
    }

    pub(super) fn api_sessions_keep(&self, url: &str) -> Resp {
        let asked = Asked::parse(url);
        if !self.feed.renew(&asked, Instant::now()) {
            return err(410, "stream ended");
        }
        if asked.active && !asked.close {
            crate::push::note_client_active(asked.idle);
        }
        json_resp(200, &json!({ "ok": true }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::mpsc::{Receiver, Sender, channel};

    const ID: &str = "0123456789abcdef0123456789abcdef";

    struct Wire(Sender<String>);

    impl Write for Wire {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .send(String::from_utf8_lossy(buf).into_owned())
                .map_err(io::Error::other)?;
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn asked(more: &str) -> Asked {
        Asked::parse(&format!("/x?viewer={ID}{more}"))
    }

    fn join(feed: &Feed, more: &str) -> Receiver<String> {
        let (tx, events) = channel();
        feed.join(asked(more), Sse::from_writer(Box::new(Wire(tx))));
        events
    }

    fn listing(sessions: Vec<Value>) -> Arc<Listing> {
        let held = Vec::new();
        Arc::new(Listing { sessions, held })
    }

    fn next(events: &Receiver<String>) -> Option<String> {
        events.recv_timeout(Duration::from_millis(300)).ok()
    }

    #[test]
    fn a_dashboard_hears_only_of_changes_and_not_before_it_is_due() {
        let feed = Feed::default();
        let events = join(&feed, "&every=5000&active=1");
        assert!(feed.wait(), "a person looks");
        let start = Instant::now();
        let list = |state: &str| listing(vec![json!({"pane": "%0", "state": state})]);
        feed.publish("mac", &list("working"), start);
        assert!(next(&events).unwrap().contains(r#""state":"working""#));
        feed.publish("mac", &list("working"), start + Duration::from_secs(5));
        feed.publish("mac", &list("idle"), start + Duration::from_secs(14));
        assert_eq!(
            next(&events),
            None,
            "the same list, then one too soon: a quiet host is looked at less often"
        );
        feed.publish("mac", &list("idle"), start + Duration::from_secs(15));
        assert!(next(&events).unwrap().contains(r#""state":"idle""#));
        feed.publish("mac", &list("error"), start + Duration::from_secs(19));
        assert_eq!(
            next(&events),
            None,
            "one change brings another, but no sooner than asked"
        );
        feed.publish("mac", &list("error"), start + Duration::from_secs(20));
        assert!(next(&events).is_some());
    }

    #[test]
    fn a_dashboard_that_returns_to_the_list_is_told_at_once() {
        let feed = Feed::default();
        let events = join(&feed, "&every=15000");
        assert!(!feed.wait(), "nobody is at it");
        let now = Instant::now();
        feed.publish("mac", &listing(Vec::new()), now);
        next(&events).unwrap();
        assert!(feed.renew(&asked("&every=5000&active=1"), now));
        assert!(feed.wait());
        feed.publish("mac", &listing(vec![json!({"pane": "%1"})]), Instant::now());
        assert!(next(&events).is_some());
    }

    #[test]
    fn a_change_of_a_file_hurries_whoever_watches_closely() {
        let feed = Feed::default();
        let file = crate::state_file("1.json");
        lock(&feed.watch).set(vec![(file.clone(), Duration::from_millis(500))]);
        let _events = join(&feed, "&every=5000");
        feed.wait();
        let start = Instant::now();
        feed.publish("mac", &listing(Vec::new()), start);
        std::fs::write(&file, "idle").unwrap();
        feed.wait();
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(500) && took < Duration::from_secs(3),
            "{took:?}"
        );

        let mut viewers = lock(&feed.viewers);
        viewers[0].every = Duration::from_secs(15);
        viewers[0].due = start + Duration::from_secs(15);
        hurry(&mut viewers, Duration::ZERO);
        assert_eq!(
            viewers[0].due,
            start + Duration::from_secs(15),
            "nobody watches this one"
        );
    }

    #[test]
    fn a_new_pane_or_state_in_a_title_is_a_change_but_a_spinner_is_not() {
        use crate::tmux::fake::{Backend, Fake, install, with};
        install(Backend::Model(Box::new(Fake::new())));
        let mut panes = Panes::default();
        let mut titled = |title: &'static str| {
            with(|f| f.vars.insert("pane_title", title));
            panes.is_new(&tmux::list_panes())
        };
        let id = "01a2a172-aaaa-7bbb-8ccc-0123456789ab";
        let title = |word: &str| -> &'static str { format!("{word} | Fix it | {id}").leak() };
        assert!(!titled("⠂ Fix it"), "the first look");
        assert!(!titled("⠐ Fix it"));
        assert!(titled(title("Working")));
        assert!(!titled(title("Working")));
        assert!(titled(title("Ready")));
        tmux::run(&["new-session", "-s", "more"]).unwrap();
        assert!(titled(title("Ready")));
    }

    #[test]
    fn a_stream_ends_when_closed_replaced_or_forgotten() {
        let feed = Feed::default();
        let first = join(&feed, "");
        let _second = join(&feed, "");
        assert_eq!(lock(&feed.viewers).len(), 1, "one stream for each dashboard");
        assert!(first.recv().is_err());
        let now = Instant::now();
        assert!(feed.renew(&asked("&close=1"), now));
        assert!(!feed.renew(&asked(""), now), "it has to open a new one");

        let forgotten = join(&feed, "");
        lock(&feed.viewers)[0].renewed = now.checked_sub(LEASE).unwrap();
        std::thread::scope(|s| {
            let waiting = s.spawn(|| feed.wait());
            assert!(forgotten.recv().is_err(), "nobody renewed it");
            let _new = join(&feed, "&active=1");
            assert!(waiting.join().unwrap());
        });
    }

    #[test]
    fn strangers_and_crowds_are_turned_away() {
        let feed = Feed::default();
        let status = |url: &str| feed.admit(Asked::parse(url)).err().map(|r| r.status_code().0);
        assert_eq!(status("/x"), Some(400));
        assert_eq!(status("/x?viewer=0123456789abcdef0123456789abcde%2f"), Some(400));
        for n in 0..MAX_VIEWERS {
            let url = format!("/x?viewer={n:032x}");
            assert_eq!(status(&url), None);
            feed.join(Asked::parse(&url), Sse::from_writer(Box::new(io::sink())));
        }
        assert_eq!(status(&format!("/x?viewer={ID}")), Some(429));
    }
}
