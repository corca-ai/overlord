//! Who looks at the sessions again and again. While somebody does, the connections that make
//! a look cheap stay open (to tmux and to Codex's app server); otherwise none is left behind.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy)]
pub enum Looker {
    Dashboards = 1,
    WebPush = 2,
}

static LOOKING: AtomicU8 = AtomicU8::new(0);

pub fn anyone() -> bool {
    LOOKING.load(Ordering::Relaxed) != 0
}

pub fn begin(who: Looker) {
    LOOKING.fetch_or(who as u8, Ordering::Relaxed);
}

pub fn end(who: Looker) {
    if LOOKING.fetch_and(!(who as u8), Ordering::Relaxed) == who as u8 {
        crate::tmux::link::close();
        crate::codex_server::close();
    }
}
