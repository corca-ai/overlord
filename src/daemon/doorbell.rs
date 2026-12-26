//! `tiny_http` serves each connection on a thread of a pool. While any thread there is free it
//! puts all new connections in a queue, also more of them than threads are free. The rest wait
//! until another connection ends, and browsers and `tailscale serve` leave theirs open for
//! minutes. A connection that ends at once frees a thread for one that waits. So the daemon
//! makes some to itself after each burst of requests, and none while nobody asks for anything.

use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

/// Before each ring: the first helps before anybody notices, the last ones what came later.
const PAUSES_MS: [u64; 4] = [20, 40, 80, 160];
const LIMIT: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub(super) struct Doorbell(SyncSender<()>);

impl Doorbell {
    pub(super) fn hang(door: SocketAddr) -> Self {
        // One more round is enough for whatever comes in the midst of one.
        let (asked, wanted) = sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("doorbell".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                while wanted.recv().is_ok() {
                    for pause in PAUSES_MS {
                        std::thread::sleep(Duration::from_millis(pause));
                        let _ = TcpStream::connect_timeout(&door, LIMIT);
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("overlord: doorbell: {e}");
        }
        Self(asked)
    }

    /// A request has come, and others may have come with it.
    pub(super) fn ring(&self) {
        let _ = self.0.try_send(());
    }
}
