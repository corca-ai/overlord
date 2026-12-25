//! Web Push notification subscription persistence, multi-host watcher, and delivery.
use crate::fs_util::{lock, write_atomic_private};
use crate::lookers::{self, Looker};
pub use crate::push_crypto::Subscription;
use crate::push_crypto::{VapidKeys, encrypt_payload, generate_p256, vapid_auth_header};
use crate::push_http::HttpClient;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

const CLIENT_ACTIVE_MS: u64 = 12_000;
const POLL_ACTIVE: Duration = Duration::from_secs(4);
const POLL_IDLE: Duration = Duration::from_secs(12);
const PUSH_DEDUP_WINDOW: Duration = Duration::from_secs(30);

fn poll_delay(any_active: bool) -> Duration {
    if any_active { POLL_ACTIVE } else { POLL_IDLE }
}
static LAST_CLIENT_ACTIVE_MS: AtomicU64 = AtomicU64::new(0);
static SUB_WAKE: Condvar = Condvar::new();

/// Records explicit user interaction (keys, pointer, seen, file save) so active
/// sessions do not buzz other devices while the user is right there.
pub fn note_client_active() {
    LAST_CLIENT_ACTIVE_MS.store(crate::now_ms(), Ordering::Relaxed);
}

fn client_recently_active() -> bool {
    let last = LAST_CLIENT_ACTIVE_MS.load(Ordering::Relaxed);
    last > 0 && crate::now_ms().saturating_sub(last) < CLIENT_ACTIVE_MS
}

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

fn post_push(
    http: &mut HttpClient,
    vapid: &VapidKeys,
    sub: &Subscription,
    payload: &[u8],
) -> Result<(u16, String), String> {
    let auth = vapid_auth_header(vapid, &sub.endpoint)?;
    let encrypted = encrypt_payload(sub, payload)?;
    let auth_header = format!("Authorization: {auth}");
    let headers = [
        "Content-Encoding: aes128gcm",
        "Content-Type: application/octet-stream",
        "TTL: 120",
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

fn send_all_with(http: &mut HttpClient, title: &str, body: &str, url: &str, tag: &str) -> usize {
    let Some((vapid, subs)) = load_push_targets() else {
        return 0;
    };
    let Ok(payload) = serde_json::to_vec(&json!({ "title": title, "body": body, "url": url, "tag": tag })) else {
        return 0;
    };
    deliver(&subs, |sub| post_push(http, &vapid, sub, &payload))
}

/// How many browsers took the message. One that has unsubscribed is forgotten.
fn deliver(subs: &[Subscription], mut post: impl FnMut(&Subscription) -> Result<(u16, String), String>) -> usize {
    let mut expired = Vec::new();
    let mut sent = 0usize;
    for sub in subs {
        match post(sub) {
            Ok((200..=299, _)) => sent += 1,
            Ok((404 | 410, detail)) => {
                eprintln!("overlord: push expired ({detail})");
                expired.push(sub.endpoint.clone());
            }
            Ok((code, detail)) => eprintln!("overlord: push failed HTTP {code}: {detail}"),
            Err(e) => eprintln!("overlord: push error: {e}"),
        }
    }
    prune_expired(&expired);
    sent
}

pub fn send_all(title: &str, body: &str, url: &str, tag: &str) -> usize {
    let Some(mut http) = HttpClient::new() else {
        eprintln!("overlord: push error: curl init failed");
        return 0;
    };
    send_all_with(&mut http, title, body, url, tag)
}

#[derive(Clone, PartialEq, Eq)]
struct PaneSnapshot {
    agent: String,
    cwd: String,
    state: String,
    pending: u64,
    bell: u64,
    is_shell: bool,
    proj: String,
    preview: String,
}

fn fetch_peer_sessions(http: &mut Option<HttpClient>, peer_url: &str) -> Option<Vec<Value>> {
    let target = format!("{}/api/sessions?watcher=1", peer_url.trim_end_matches('/'));
    if http.is_none() {
        *http = HttpClient::new();
    }
    let body = http.as_mut()?.get(&target, 2000)?;
    serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.get("sessions").and_then(Value::as_array).cloned())
}

fn session_preview(v: &Value) -> String {
    ["activity", "latest_response", "message"]
        .iter()
        .find_map(|k| v.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
        .unwrap_or("")
        .chars()
        .take(140)
        .collect()
}

fn snapshot_from_session(v: &Value) -> Option<(String, PaneSnapshot)> {
    let agent = v.get("agent").and_then(Value::as_str).unwrap_or("shell").to_string();
    let is_shell = agent == "shell";
    let pane = v.get("pane")?.as_str()?.to_string();
    let state = v.get("state").and_then(Value::as_str).unwrap_or("idle").to_string();
    let pending = v
        .get("pending_questions")
        .or_else(|| v.get("pendingQuestions"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let bell = v.get("bell").and_then(Value::as_u64).unwrap_or(0);
    let cwd = v.get("cwd").and_then(Value::as_str).unwrap_or("").to_string();
    let proj = cwd.rsplit('/').next().unwrap_or(&cwd).to_string();
    Some((
        pane,
        PaneSnapshot {
            agent,
            cwd,
            state,
            pending,
            bell,
            is_shell,
            proj,
            preview: session_preview(v),
        },
    ))
}

fn is_active_state(state: &str) -> bool {
    state == "working"
}

fn notif_body(preview: &str, fallback: &str) -> String {
    if preview.is_empty() { fallback } else { preview }.to_string()
}

fn agent_transition(host: &str, prev: &PaneSnapshot, cur: &PaneSnapshot) -> Option<(&'static str, String, String)> {
    let newly_needs = (cur.state == "needs_you" && prev.state != "needs_you") || (cur.pending > 0 && prev.pending == 0);
    if newly_needs {
        return Some((
            "needs_you",
            format!("{host} · {} needs you", cur.proj),
            notif_body(&cur.preview, "Waiting for your response"),
        ));
    }
    if cur.state == "error" && prev.state != "error" {
        return Some((
            "error",
            format!("{host} · {} error", cur.proj),
            notif_body(&cur.preview, "Agent encountered an error"),
        ));
    }
    if is_active_state(&prev.state) && cur.state == "idle" {
        return Some((
            "idle",
            format!("{host} · {} finished", cur.proj),
            notif_body(&cur.preview, "Task completed"),
        ));
    }
    None
}

fn transition_notification(
    host: &str,
    prev: &PaneSnapshot,
    cur: &PaneSnapshot,
) -> Option<(&'static str, String, String)> {
    if !cur.is_shell
        && let Some(hit) = agent_transition(host, prev, cur)
    {
        return Some(hit);
    }
    if cur.bell > prev.bell && cur.is_shell == prev.is_shell {
        return Some((
            "bell",
            format!("{host} · {} finished", cur.proj),
            notif_body(&cur.preview, "Terminal bell"),
        ));
    }
    None
}

#[derive(Default)]
struct PushDedup {
    /// Panes that already pushed during their current turn (prevents bell + log double pushes).
    turn_notified: HashSet<String>,
    /// Last push timestamp per pane (coalesces rapid bells and bell/log races).
    last_pushed: HashMap<String, Instant>,
}

impl PushDedup {
    fn reset_if_resumed(&mut self, key: &str, prev: &PaneSnapshot, cur: &PaneSnapshot) {
        if !is_active_state(&prev.state) && is_active_state(&cur.state) {
            self.turn_notified.remove(key);
            self.last_pushed.remove(key);
        }
    }

    fn check(
        &mut self,
        key: &str,
        prev: &PaneSnapshot,
        cur: &PaneSnapshot,
        now: Instant,
    ) -> Option<(&'static str, String, String)> {
        self.reset_if_resumed(key, prev, cur);
        let host = key.split('|').next().unwrap_or("");
        let (event, title, body) = transition_notification(host, prev, cur)?;
        let urgent = matches!(event, "needs_you" | "error");
        let within_cooldown = self
            .last_pushed
            .get(key)
            .is_some_and(|t| now.saturating_duration_since(*t) < PUSH_DEDUP_WINDOW);
        let idle_new_bell = prev.state == "idle" && cur.state == "idle" && cur.bell > prev.bell;
        if !urgent && (within_cooldown || (self.turn_notified.contains(key) && !idle_new_bell)) {
            return None;
        }
        if !cur.is_shell && !is_active_state(&cur.state) && cur.state != "running" {
            self.turn_notified.insert(key.to_string());
        }
        self.last_pushed.insert(key.to_string(), now);
        Some((event, title, body))
    }

    fn clear(&mut self) {
        self.turn_notified.clear();
        self.last_pushed.clear();
    }

    fn retain_live(&mut self, live: &HashMap<String, PaneSnapshot>) {
        self.turn_notified.retain(|k| live.contains_key(k));
        self.last_pushed.retain(|k, _| live.contains_key(k));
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

fn push_send_tx() -> &'static std::sync::mpsc::SyncSender<(String, String, String, String)> {
    static TX: OnceLock<std::sync::mpsc::SyncSender<(String, String, String, String)>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<(String, String, String, String)>(64);
        let _ = std::thread::Builder::new()
            .name("push-send".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut http: Option<HttpClient> = None;
                while let Ok((title, body, url, tag)) = rx.recv() {
                    if http.is_none() {
                        http = HttpClient::new();
                    }
                    if let Some(client) = http.as_mut() {
                        let _ = send_all_with(client, &title, &body, &url, &tag);
                    }
                }
            });
        tx
    })
}

#[derive(Default)]
struct WatcherState {
    seen: HashMap<String, PaneSnapshot>,
    dedup: PushDedup,
    stale_peers: HashSet<String>,
    http: Option<HttpClient>,
    seeded: bool,
}

impl WatcherState {
    fn reset(&mut self) {
        self.seen.clear();
        self.dedup.clear();
        self.stale_peers.clear();
        self.seeded = false;
    }

    fn check_transition(&mut self, host: &str, pane: &str, key: &str, cur: &PaneSnapshot) {
        let Some(prev) = self.seen.get(key) else { return };
        let Some((event, title, body)) = self.dedup.check(key, prev, cur, Instant::now()) else {
            return;
        };
        if crate::ext::has_external_notifiers() {
            let transition = overlord_core::StateTransition {
                host: host.into(),
                pane: pane.into(),
                agent: cur.agent.clone(),
                cwd: cur.cwd.clone(),
                from: prev.state.clone(),
                to: event.into(),
                message: Some(body.clone()),
                timestamp: crate::now_ms(),
            };
            let _ = ext_notify_tx().try_send(transition);
        }
        if client_recently_active() || !crate::ext::is_enabled("web-push") || !has_subscriptions() {
            return;
        }
        let url = format!("/t/{host}/{}", pane.trim_start_matches('%'));
        let tag = format!("overlord:{host}:{pane}");
        let _ = push_send_tx().try_send((title, body, url, tag));
    }

    fn observe_host(&mut self, host: &str, items: Vec<Value>, notify: bool, next: &mut HashMap<String, PaneSnapshot>) {
        for item in items {
            if let Some((pane, snap)) = snapshot_from_session(&item) {
                let key = format!("{host}|{pane}");
                if self.seeded && notify {
                    self.check_transition(host, &pane, &key, &snap);
                }
                next.insert(key, snap);
            }
        }
    }

    fn retain_host(&self, host: &str, next: &mut HashMap<String, PaneSnapshot>) {
        let prefix = format!("{host}|");
        for (k, v) in &self.seen {
            if k.starts_with(&prefix) {
                next.insert(k.clone(), v.clone());
            }
        }
    }

    fn poll_once(&mut self, self_name: &str, peers: &[(String, String)], local_sessions: &dyn Fn() -> Vec<Value>) {
        let mut next = HashMap::new();
        self.observe_host(self_name, local_sessions(), true, &mut next);
        let skip_peers = client_recently_active() && !crate::ext::has_external_notifiers();
        for (peer_name, peer_url) in peers.iter().filter(|(_, u)| !u.is_empty()) {
            if skip_peers {
                self.stale_peers.insert(peer_name.clone());
                self.retain_host(peer_name, &mut next);
            } else if let Some(items) = fetch_peer_sessions(&mut self.http, peer_url) {
                let notify = !self.stale_peers.remove(peer_name);
                self.observe_host(peer_name, items, notify, &mut next);
            } else {
                self.retain_host(peer_name, &mut next);
            }
        }
        self.dedup.retain_live(&next);
        self.seen = next;
        self.seeded = true;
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
                let any_active = state.seen.values().any(|s| is_active_state(&s.state));
                let delay = poll_delay(any_active);
                std::thread::sleep(delay);
            }
        });
}

#[cfg(test)]
#[path = "push_tests.rs"]
mod tests;
