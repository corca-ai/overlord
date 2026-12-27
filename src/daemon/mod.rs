//! `overlord daemon`: on-demand file-backed state and HTTP API.

mod assets;
mod doorbell;
mod ext_api;
mod feed;
mod files_api;
mod http_util;
mod images;
mod input;
mod peer;
mod push_api;
mod routes;
mod scan;
mod seen;
mod subproc;
mod tailnet;
mod team_api;
mod team_caller;
mod team_link;
mod uploads;
mod voice;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::Value;
use tiny_http::Server;

use http_util::origin_of;
use scan::ScanCache;
use seen::{IdleSettle, load_seen};

pub use scan::print_scan;
pub(crate) use subproc::output_within;
pub use team_link::one_way_hosts;

pub struct Config {
    pub listen: String,
    pub name: String,
    pub peers: Vec<(String, String)>, // (name, base url)
    /// Hosts that cannot dial the others.
    pub one_way: Vec<String>,
}

impl Config {
    /// The peers without this host itself, which its own list may name.
    fn others(&self) -> impl Iterator<Item = &(String, String)> {
        self.peers.iter().filter(|(name, _)| name != &self.name)
    }
}

type States = Arc<Mutex<crate::file_state::Tracker>>;

/// Requests are handled by a few workers so that one slow tmux call cannot stop the
/// dashboard's polling and input with it. What has yet to arrive waits in `uploads`.
const WORKERS: usize = 16;

struct Http {
    cfg: Config,
    states: States,
    /// Short-lived shared scan cache so concurrent multi-device polls reuse one scan.
    scan_cache: Mutex<ScanCache>,
    /// Serializes cache-miss scans so concurrent polls share one scan instead of thundering.
    scan_flight: Mutex<scan::Bells>,
    /// Last acknowledged stop fingerprint per pane so checking on one device clears all devices.
    seen: Mutex<HashMap<String, String>>,
    /// Debounces brief working -> idle flashes before showing the unseen blue dot.
    idle_settle: Mutex<IdleSettle>,
    /// Per-pane serialization and retried request-ID deduplication for `/api/keys`.
    input: Mutex<HashMap<String, Arc<Mutex<VecDeque<String>>>>>,
    /// Per-pane pending tmux `Ctrl+B` prefix timestamp.
    prefix: Mutex<HashMap<String, Instant>>,
    /// Dashboards that are told of session changes as they happen.
    feed: feed::Feed,
    quotas: crate::quota::Cache,
    /// What agents wrote to those of this host.
    inboxes: crate::team::Inboxes,
    links: team_link::Links,
    tailnet_cache: Mutex<Option<(Instant, Value)>>,
    allowed_hosts: HashSet<String>,
    allowed_origins: HashSet<String>,
    access: peer::Access,
    /// Per-daemon random capability token required in `/view/<token>/<pane>/...` URLs
    /// so untrusted cross-origin `Origin: null` iframes cannot guess readable file URLs.
    view_token: String,
}

fn generate_view_token() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        let now = crate::now_ms().to_le_bytes();
        let pid = std::process::id().to_le_bytes();
        bytes[..8].copy_from_slice(&now);
        bytes[8..12].copy_from_slice(&pid);
    }
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn build_allowed_sets(cfg: &Config) -> (HashSet<String>, HashSet<String>) {
    let port = cfg.listen.rsplit(':').next().unwrap_or("7377");
    let mut hosts: HashSet<String> = [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]
    .into();
    let mut origins: HashSet<String> = [
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
        format!("http://[::1]:{port}"),
    ]
    .into();
    for (_, url) in &cfg.peers {
        if let Some((o, h)) = origin_of(url) {
            let o = o.to_ascii_lowercase();
            let h = h.to_ascii_lowercase();
            // Browsers and tailscale serve may omit default ports (:443 / :80) in Host and Origin.
            if let Some(bare) = o.strip_prefix("https://").and_then(|s| s.strip_suffix(":443")) {
                origins.insert(format!("https://{bare}"));
                hosts.insert(bare.to_string());
            } else if let Some(bare) = o.strip_prefix("http://").and_then(|s| s.strip_suffix(":80")) {
                origins.insert(format!("http://{bare}"));
                hosts.insert(bare.to_string());
            }
            origins.insert(o);
            hosts.insert(h);
        }
    }
    (hosts, origins)
}

impl Http {
    fn new(cfg: Config, states: States, quotas: crate::quota::Cache) -> Self {
        let (allowed_hosts, allowed_origins) = build_allowed_sets(&cfg);
        Self {
            access: peer::Access::from_env(&cfg.listen),
            cfg,
            states,
            scan_cache: Mutex::new(ScanCache::default()),
            scan_flight: Mutex::new(scan::Bells::load()),
            seen: Mutex::new(load_seen()),
            idle_settle: Mutex::new(IdleSettle::default()),
            input: Mutex::new(HashMap::new()),
            prefix: Mutex::new(HashMap::new()),
            feed: feed::Feed::default(),
            quotas,
            inboxes: crate::team::Inboxes::load(),
            links: team_link::Links::default(),
            tailnet_cache: Mutex::new(None),
            allowed_hosts,
            allowed_origins,
            view_token: generate_view_token(),
        }
    }
}

fn build_http(cfg: Config, states: States) -> Arc<Http> {
    let quota_peers = cfg.others().map(|(_, url)| url.clone()).collect();
    let quotas = crate::quota::start(quota_peers);
    Arc::new(Http::new(cfg, states, quotas))
}

fn raise_nofile_limit() {
    const TARGET: libc::rlim_t = 8192;
    let mut rl = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `rl` is a valid, initialized `libc::rlimit` pointer.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut rl) } != 0 {
        return;
    }
    let next = TARGET.min(rl.rlim_max);
    if next <= rl.rlim_cur {
        return;
    }
    rl.rlim_cur = next;
    // SAFETY: `rl` is a valid `libc::rlimit` pointer with `rlim_cur <= rlim_max`.
    let _ = unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &rl) };
}

fn spawn_feed(http: Arc<Http>) {
    let feed = std::thread::Builder::new().name("feed".into());
    if let Err(e) = feed.spawn(move || {
        loop {
            http.feed_once();
        }
    }) {
        eprintln!("overlord: feed: {e}");
    }
}

/// Looks after unread messages; it sleeps while there are none and nobody's time to wait runs out.
fn spawn_postman(http: Arc<Http>) {
    let postman = std::thread::Builder::new().name("postman".into());
    if let Err(e) = postman.spawn(move || {
        loop {
            http.inboxes.until_next_look();
            http.follow_agents(&http.cached_scan());
        }
    }) {
        eprintln!("overlord: postman: {e}");
    }
}

fn spawn_workers(server: Arc<Server>, http: Arc<Http>) {
    let bell = server.server_addr().to_ip().map(doorbell::Doorbell::hang);
    let workers: Vec<_> = (0..WORKERS)
        .filter_map(|n| {
            let (server, http, bell) = (server.clone(), http.clone(), bell.clone());
            std::thread::Builder::new()
                .name(format!("http-{n}"))
                .spawn(move || {
                    while let Ok(req) = server.recv() {
                        if let Some(bell) = &bell {
                            bell.ring();
                        }
                        uploads::handle(&http, req);
                    }
                    // Exit immediately so long-lived SSE workers never block launchd/systemd restart.
                    eprintln!("overlord: listener closed; exiting for service restart");
                    std::process::exit(1);
                })
                .map_err(|e| eprintln!("overlord: http worker: {e}"))
                .ok()
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
}

pub fn run(cfg: Config) {
    raise_nofile_limit();
    let states: States = Arc::new(Mutex::new(crate::file_state::Tracker::persistent(crate::state_file(
        "transcripts.json",
    ))));
    let server = match Server::http(&cfg.listen) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("overlord: cannot listen on {}: {e}", cfg.listen);
            std::process::exit(1);
        }
    };
    crate::viewport::recover();
    crate::metrics::start();
    crate::team::cli::announce(&cfg.listen);
    eprintln!("overlord: {} listening on http://{}", cfg.name, cfg.listen);
    let push_peers: Vec<(String, String)> = cfg.others().cloned().collect();
    let push_self = cfg.name.clone();
    let http = build_http(cfg, states);
    let push_http = Arc::clone(&http);
    crate::push::spawn_watcher(
        push_self,
        push_peers,
        Arc::new(move || push_http.local_session_values()),
    );
    spawn_feed(Arc::clone(&http));
    spawn_postman(Arc::clone(&http));
    team_link::start(&http);
    spawn_workers(Arc::new(server), http);
}
