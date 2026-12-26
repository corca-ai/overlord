//! Requests whose body has yet to arrive. A phone that vanishes in the middle of one leaves it
//! unfinished until its connection ends, and `tiny_http` waits for the rest even of a request
//! that was refused. A few of those would hold every worker, so each gets a thread of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tiny_http::Request;

use super::Http;
use super::http_util::{err, header};

/// `tiny_http` reads a body of this size before it hands over the request.
const READ_AHEAD: u64 = 1024;
const MAX_UPLOADS: usize = 64;

static UPLOADS: AtomicUsize = AtomicUsize::new(0);

struct Place;

impl Place {
    fn take() -> Option<Self> {
        // One too many is given back at once, as it is dropped.
        let place = Self;
        (UPLOADS.fetch_add(1, Ordering::Relaxed) < MAX_UPLOADS).then_some(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        UPLOADS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// More than there may be memory for. Every route has a smaller limit of its own.
const MAX_BODY: u64 = 256 * 1024 * 1024;

pub(super) fn oversized(req: &Request) -> bool {
    header(req, "Content-Length").is_some_and(|length| length.parse::<u64>().is_ok_and(|length| length > MAX_BODY))
}

/// `tiny_http` reads what is left of a body when it lets go of the request, into a buffer
/// as large as the length the request claims. A false claim would end the daemon, so such a
/// request is answered and never let go of: it costs its connection for good, and no memory.
pub(super) fn refuse_unread(req: Request, code: u16, reason: &str) {
    std::mem::forget(req.upgrade("none", err(code, reason)));
}

fn is_arriving(req: &Request) -> bool {
    let long = |length: &str| length.parse::<u64>().is_ok_and(|length| length > READ_AHEAD);
    header(req, "Transfer-Encoding").is_some()
        || header(req, "Expect").is_some()
        || header(req, "Content-Length").is_some_and(long)
}

pub(super) fn handle(http: &Arc<Http>, req: Request) {
    if !is_arriving(&req) {
        http.handle(req);
        return;
    }
    let Some(place) = Place::take() else {
        refuse_unread(req, 503, "too many uploads");
        return;
    };
    let http = Arc::clone(http);
    let upload = std::thread::Builder::new().name("upload".into());
    let spawned = upload.spawn(move || {
        http.handle(req);
        drop(place);
    });
    if let Err(e) = spawned {
        eprintln!("overlord: upload: {e}");
    }
}
