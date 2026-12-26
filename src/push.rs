//! Web Push notification subscription persistence, multi-host watcher, and delivery.
use crate::fs_util::{lock, write_atomic_private};
use crate::lookers::{self, Looker};
pub use crate::push_crypto::Subscription;
use crate::push_crypto::{VapidKeys, encrypt_payload, generate_p256, vapid_auth_header};
use crate::push_http::HttpClient;
use crate::push_presence::{Held, Presence, began, since_left};
pub use crate::push_presence::{note_client_active, note_client_assumed, note_client_there};
use crate::push_transition::{PaneSnapshot, PushDedup, is_active_state, snapshot_from_session};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const POLL_ACTIVE: Duration = Duration::from_secs(4);
const POLL_IDLE: Duration = Duration::from_secs(12);
const RETRY_AFTER: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(2)
};

fn poll_delay(any_active: bool) -> Duration {
    if any_active { POLL_ACTIVE } else { POLL_IDLE }
}
static SUB_WAKE: Condvar = Condvar::new();

struct Store {
    vapid: VapidKeys,
    subs: Vec<Subscription>,
}

fn load_or_create_vapid() -> VapidKeys {
    let path = crate::state_file("vapid.json");
    if let Ok(raw) = std::fs::read_to_string(&path)
        && let Ok(keys) = serde_json::from_str::<VapidKeys>(&raw)
        && B64.decode(&keys.private_key).is_ok()
        && B64.decode(&keys.public_key).is_ok()
    {
        return keys;
    }
    let (secret, pub_bytes) = match generate_p256() {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("overlord: vapid keygen: {e}");
            return VapidKeys {
                private_key: String::new(),
                public_key: String::new(),
            };
        }
    };
    let keys = VapidKeys {
        private_key: B64.encode(secret.to_bytes()),
        public_key: B64.encode(pub_bytes),
    };
    if let Ok(json) = serde_json::to_vec(&keys) {
        let _ = write_atomic_private(&path, &json);
    }
    keys
}

fn load_subs() -> Vec<Subscription> {
    let path = crate::state_file("push-subs.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_subs(subs: &[Subscription]) {
    if let Ok(json) = serde_json::to_vec(subs) {
        let _ = write_atomic_private(&crate::state_file("push-subs.json"), &json);
    }
}

fn load_store() -> Mutex<Store> {
    Mutex::new(Store {
        vapid: load_or_create_vapid(),
        subs: load_subs(),
    })
}

#[cfg(test)]
fn store() -> &'static Mutex<Store> {
    thread_local!(static STORE: &'static Mutex<Store> = Box::leak(Box::new(load_store())));
    STORE.with(|s| *s)
}

#[cfg(not(test))]
fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(load_store)
}

pub fn public_key() -> String {
    lock(store()).vapid.public_key.clone()
}

pub fn has_subscriptions() -> bool {
    !lock(store()).subs.is_empty()
}

pub fn subscribe(sub: Subscription) -> Result<(), String> {
    if !sub.endpoint.starts_with("https://") || sub.endpoint.len() > 2048 {
        return Err("invalid push endpoint".into());
    }
    let pub_bytes = B64.decode(&sub.p256dh).map_err(|_| "invalid p256dh")?;
    let auth_bytes = B64.decode(&sub.auth).map_err(|_| "invalid auth")?;
    if pub_bytes.len() != 65 || auth_bytes.len() != 16 {
        return Err("invalid push key length".into());
    }
    let mut s = lock(store());
    if let Some(existing) = s.subs.iter_mut().find(|x| x.endpoint == sub.endpoint) {
        *existing = sub;
    } else {
        if s.subs.len() >= 16 {
            s.subs.remove(0);
        }
        s.subs.push(sub);
    }
    save_subs(&s.subs);
    SUB_WAKE.notify_all();
    Ok(())
}

pub fn unsubscribe(endpoint: &str) {
    let mut s = lock(store());
    let before = s.subs.len();
    s.subs.retain(|x| x.endpoint != endpoint);
    if s.subs.len() != before {
        save_subs(&s.subs);
    }
}

/// A phone that was out of reach gets the newest message of each pane, not all of them.
fn topic(tag: &str) -> String {
    B64.encode(&Sha256::digest(tag.as_bytes())[..24])
}

fn post_push(
    http: &mut HttpClient,
    vapid: &VapidKeys,
    sub: &Subscription,
    (tag, payload): (&str, &[u8]),
) -> Result<(u16, String), String> {
    let auth = vapid_auth_header(vapid, &sub.endpoint)?;
    let encrypted = encrypt_payload(sub, payload)?;
    let topic = format!("Topic: {}", topic(tag));
    let auth_header = format!("Authorization: {auth}");
    let headers = [
        "Content-Encoding: aes128gcm",
        "Content-Type: application/octet-stream",
        "TTL: 3600",
        topic.as_str(),
        "Urgency: high",
        auth_header.as_str(),
    ];
    http.post(&sub.endpoint, &headers, &encrypted, 8_000)
}

fn prune_expired(expired: &[String]) {
    if !expired.is_empty() {
        let mut s = lock(store());
        s.subs.retain(|x| !expired.contains(&x.endpoint));
        save_subs(&s.subs);
    }
}

fn load_push_targets() -> Option<(VapidKeys, Vec<Subscription>)> {
    if !crate::ext::is_enabled("web-push") {
        return None;
    }
    let s = lock(store());
    (!s.subs.is_empty()).then(|| (s.vapid.clone(), s.subs.clone()))
}

fn send_all_with(http: &mut HttpClient, (title, body): (&str, &str), url: &str, tag: &str, retry: bool) -> usize {
    let Some((vapid, subs)) = load_push_targets() else {
        return 0;
    };
    let Ok(payload) = serde_json::to_vec(&json!({ "title": title, "body": body, "url": url, "tag": tag })) else {
        return 0;
    };
    deliver(&subs, retry, |sub| post_push(http, &vapid, sub, (tag, &payload)))
}

/// How many browsers took the message. One that has unsubscribed is forgotten. A push service
/// that could not be reached, or was busy, is asked once more after all the others.
fn deliver(
    subs: &[Subscription],
    retry: bool,
    mut post: impl FnMut(&Subscription) -> Result<(u16, String), String>,
) -> usize {
    let mut expired = Vec::new();
    let mut later = Vec::new();
    let mut sent = 0usize;
    for sub in subs {
        match post(sub) {
            Ok((200..=299, _)) => sent += 1,
            Ok((404 | 410, detail)) => {
                eprintln!("overlord: push expired ({detail})");
                expired.push(sub.endpoint.clone());
            }
            Err(_) | Ok((429 | 500..=599, _)) if retry => later.push(sub.clone()),
            Ok((code, detail)) => eprintln!("overlord: push failed HTTP {code}: {detail}"),
            Err(e) => eprintln!("overlord: push error: {e}"),
        }
    }
    prune_expired(&expired);
    if !later.is_empty() {
        std::thread::sleep(RETRY_AFTER);
        sent += deliver(&later, false, post);
    }
    sent
}

/// Sends once, for somebody who waits for the outcome.
pub fn send_all(title: &str, body: &str, url: &str, tag: &str) -> usize {
    let Some(mut http) = HttpClient::new() else {
        eprintln!("overlord: push error: curl init failed");
        return 0;
    };
    send_all_with(&mut http, (title, body), url, tag, false)
}

fn fetch_peer_sessions(http: &mut Option<HttpClient>, peer_url: &str) -> Option<Vec<Value>> {
    let target = format!("{}/api/sessions?watcher=1", peer_url.trim_end_matches('/'));
    if http.is_none() {
        *http = HttpClient::new();
    }
    let body = http.as_mut()?.get(&target, 2000)?;
    match serde_json::from_slice::<Value>(&body).ok()?.get_mut("sessions")?.take() {
        Value::Array(sessions) => Some(sessions),
        _ => None,
    }
}

fn ext_notify_tx() -> &'static std::sync::mpsc::SyncSender<overlord_core::StateTransition> {
    static TX: OnceLock<std::sync::mpsc::SyncSender<overlord_core::StateTransition>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<overlord_core::StateTransition>(64);
        let _ = std::thread::Builder::new().name("ext-notify".into()).spawn(move || {
            while let Ok(transition) = rx.recv() {
                crate::ext::notify_external(&transition);
            }
        });
        tx
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub title: String,
    pub body: String,
    pub host: String,
    pub pane: String,
}

impl Message {
    fn send(&self, http: &mut HttpClient) -> usize {
        let url = format!("/t/{}/{}", self.host, self.pane.trim_start_matches('%'));
        let tag = format!("overlord:{}:{}", self.host, self.pane);
        send_all_with(http, (&self.title, &self.body), &url, &tag, true)
    }
}

fn push_send_tx() -> &'static std::sync::mpsc::SyncSender<Message> {
    static TX: OnceLock<std::sync::mpsc::SyncSender<Message>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Message>(64);
        let _ = std::thread::Builder::new()
            .name("push-send".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut http: Option<HttpClient> = None;
                while let Ok(m) = rx.recv() {
                    if http.is_none() {
                        http = HttpClient::new();
                    }
                    if let Some(client) = http.as_mut() {
                        let _ = m.send(client);
                    }
                }
            });
        tx
    })
}

fn tell_extensions(from: &str, to: &str, cur: &PaneSnapshot, message: &Message) {
    let transition = overlord_core::StateTransition {
        host: message.host.clone(),
        pane: message.pane.clone(),
        agent: cur.agent.clone(),
        cwd: cur.cwd.clone(),
        from: from.into(),
        to: to.into(),
        message: Some(message.body.clone()),
        timestamp: crate::now_ms(),
    };
    let _ = ext_notify_tx().try_send(transition);
}

/// How a host's answer is compared with the one before it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Regular,
    /// The first after a time in which the host was not asked, because somebody was at a dashboard.
    AfterPause,
}

#[derive(Default)]
struct WatcherState {
    seen: HashMap<String, PaneSnapshot>,
    dedup: PushDedup,
    held: Held,
    presence: Presence,
    /// When each host last answered.
    looked: HashMap<String, u64>,
    outbox: Vec<Message>,
    stale_peers: HashSet<String>,
    /// The hosts that did not answer when last asked.
    silent: HashSet<String>,
    http: Option<HttpClient>,
    seeded: bool,
}

impl WatcherState {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// What the pane is compared with: how it was at the last look, or when somebody left.
    fn before(&mut self, key: &str, cur: &PaneSnapshot, look: Look) -> Option<PaneSnapshot> {
        let prev = self.seen.get(key)?;
        if look == Look::Regular {
            return Some(prev.clone());
        }
        let prev = since_left(prev, cur, self.presence.there);
        if prev.state != cur.state {
            self.dedup.forget(key);
        }
        Some(prev)
    }

    /// Announces what changed, or holds it back while somebody is at a dashboard.
    fn check_transition(&mut self, host: &str, pane: &str, cur: &PaneSnapshot, look: Look) {
        let key = format!("{host}|{pane}");
        let Some(prev) = self.before(&key, cur, look) else {
            return;
        };
        let Some((event, title, body)) = self.dedup.check(&key, &prev, cur, Instant::now()) else {
            self.outbox.extend(self.held.release(&key, cur, self.presence));
            return;
        };
        let (host, pane) = (host.to_string(), pane.to_string());
        let looked = self.looked.get(&host).copied().unwrap_or(0);
        let message = Message {
            title,
            body,
            host,
            pane,
        };
        if crate::ext::has_external_notifiers() {
            tell_extensions(&prev.state, event, cur, &message);
        } else if event == "bell" && self.presence.recent() {
            // A bell nobody was told of must not silence the end of the turn that follows it.
            self.dedup.forget(&key);
        }
        if look == Look::Regular && !self.presence.recent() {
            self.held.drop_pane(&key);
            self.outbox.push(message);
        } else {
            let at = began(&prev, cur, looked, self.presence.now);
            self.held.hold(key, message, cur, at);
        }
    }

    fn observe_host(&mut self, host: &str, items: &[Value], look: Look, next: &mut HashMap<String, PaneSnapshot>) {
        for (pane, snap) in items.iter().filter_map(snapshot_from_session) {
            if self.seeded {
                self.check_transition(host, &pane, &snap, look);
            }
            next.insert(format!("{host}|{pane}"), snap);
        }
        self.looked.insert(host.into(), self.presence.now);
    }

    fn retain_host(&self, host: &str, next: &mut HashMap<String, PaneSnapshot>) {
        let prefix = format!("{host}|");
        for (k, v) in &self.seen {
            if k.starts_with(&prefix) {
                next.insert(k.clone(), v.clone());
            }
        }
    }

    fn observe_peer(&mut self, name: &str, url: &str, skip: bool, next: &mut HashMap<String, PaneSnapshot>) {
        if skip {
            self.stale_peers.insert(name.into());
            self.retain_host(name, next);
        } else if let Some(items) = fetch_peer_sessions(&mut self.http, url) {
            let look = if self.stale_peers.remove(name) {
                Look::AfterPause
            } else {
                Look::Regular
            };
            self.silent.remove(name);
            self.observe_host(name, &items, look, next);
        } else {
            self.silent.insert(name.into());
            self.retain_host(name, next);
        }
    }

    fn poll_once(&mut self, self_name: &str, peers: &[(String, String)], local_sessions: &dyn Fn() -> Vec<Value>) {
        let mut next = HashMap::new();
        let items = local_sessions();
        self.presence = Presence::current();
        self.observe_host(self_name, &items, Look::Regular, &mut next);
        let skip_peers = self.presence.recent() && !crate::ext::has_external_notifiers();
        for (name, url) in peers.iter().filter(|(_, u)| !u.is_empty()) {
            self.observe_peer(name, url, skip_peers, &mut next);
        }
        self.dedup.retain_live(&next);
        self.held.retain_live(&next);
        self.seen = next;
        self.seeded = true;
    }

    fn flush(&mut self) {
        let wanted = crate::ext::is_enabled("web-push") && has_subscriptions();
        for message in self.outbox.drain(..).filter(|_| wanted) {
            let _ = push_send_tx().try_send(message);
        }
    }

    /// Whether to look again soon: an agent may stop, or somebody may have left.
    /// Of a host that sleeps nothing is to be expected, whatever its agents did before.
    fn expecting(&self) -> bool {
        let awake = |key: &str| key.split_once('|').is_none_or(|(host, _)| !self.silent.contains(host));
        !self.held.is_empty() || self.seen.iter().any(|(key, s)| is_active_state(&s.state) && awake(key))
    }
}

pub fn wake_watcher() {
    let _guard = lock(store());
    SUB_WAKE.notify_all();
}

fn should_watch() -> bool {
    (crate::ext::is_enabled("web-push") && has_subscriptions()) || crate::ext::has_external_notifiers()
}

fn wait_for_subscriptions() {
    let guard = lock(store());
    let _guard = SUB_WAKE
        .wait_while(guard, |s| {
            !(crate::ext::is_enabled("web-push") && !s.subs.is_empty()) && !crate::ext::has_external_notifiers()
        })
        .unwrap_or_else(std::sync::PoisonError::into_inner);
}

/// Spawns a background watcher that monitors local + peer sessions whenever Web Push
/// subscriptions or external notifier extensions are active on this daemon.
pub fn spawn_watcher(
    self_name: String,
    peers: Vec<(String, String)>,
    local_sessions: Arc<dyn Fn() -> Vec<Value> + Send + Sync>,
) {
    let _ = std::thread::Builder::new()
        .name("push-watcher".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let mut state = WatcherState::default();
            loop {
                if !should_watch() {
                    state.reset();
                    lookers::end(Looker::WebPush);
                    wait_for_subscriptions();
                }
                lookers::begin(Looker::WebPush);
                state.poll_once(&self_name, &peers, &*local_sessions);
                state.flush();
                std::thread::sleep(poll_delay(state.expecting()));
            }
        });
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
