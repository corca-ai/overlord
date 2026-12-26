//! Ten-minute, demand-gated quota cache. HTTP handlers never start provider requests.
use crate::fs_util::{lock, write_atomic};
use crate::push_http::HttpClient;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
pub type Cache = Arc<Mutex<Value>>;
const REFRESH_MS: u64 = 600_000;
const EXPIRED_RETRY_MS: u64 = 60_000;
const RESET_GRACE_MS: u64 = 2_000;
const STALE_RESET_MS: u64 = 300_000;
const CLOCK_SKEW_MS: u64 = 300_000;
const IDLE_CUTOFF_MS: u64 = 30 * 60_000;
static LAST_DEMAND: AtomicU64 = AtomicU64::new(0);
static ASKED: AtomicBool = AtomicBool::new(false);
fn wake() -> &'static (Mutex<bool>, Condvar) {
    static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();
    WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}
/// Marks dashboard demand so the background collector refreshes while active and sleeps while idle.
pub fn touch() {
    let now = crate::now_ms();
    let prev = LAST_DEMAND.swap(now, Ordering::Relaxed);
    if now.saturating_sub(prev) >= IDLE_CUTOFF_MS {
        wake_collector();
    }
}
fn wake_collector() {
    let (mutex, cvar) = wake();
    *lock(mutex) = true;
    cvar.notify_one();
}
/// Collects again now: where the figures come from has changed.
pub fn refresh_soon() {
    ASKED.store(true, Ordering::Relaxed);
    wake_collector();
}
fn load_initial() -> Value {
    let path = crate::state_file("quotas.json");
    std::fs::read(&path)
        .ok()
        .filter(|b| b.len() <= 512 * 1024)
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(valid)
        .unwrap_or_else(|| json!({"accounts":[],"updated_at":0}))
}

fn poll_peer(http: &mut Option<HttpClient>, shared: &Cache, url: &str) {
    if http.is_none() {
        *http = HttpClient::new();
    }
    // Asked for itself, not for somebody who looks: two hosts would keep each other at work.
    let target = format!("{url}/api/quotas?watcher=1");
    let Some(body) = http.as_mut().and_then(|c| c.get(&target, 4_000)) else {
        return;
    };
    if body.len() > 512 * 1024 {
        return;
    }
    if let Ok(value) = serde_json::from_slice::<Value>(&body)
        && valid(&value)
    {
        remember(shared, &value);
    }
}

fn refresh_once(shared: &Cache, peers: &[String], http: &mut Option<HttpClient>) {
    let value = crate::quota_collect::collect();
    if valid(&value) {
        let mut current = lock(shared);
        let value = retain_on_failure(&current, value);
        *current = value;
        drop(current);
        persist(shared);
    }
    for url in peers {
        poll_peer(http, shared, url);
    }
}

/// The next reset to look at. One that a refresh long after it still reports is no news.
fn earliest_reset_ms(value: &Value, last_refresh: u64) -> Option<u64> {
    value["accounts"]
        .as_array()?
        .iter()
        .filter(|a| a["error"].as_str().is_none_or(str::is_empty))
        .filter_map(|a| a["windows"].as_array())
        .flatten()
        .filter_map(|w| w["resets_at"].as_u64().filter(|&s| s > 0))
        .map(|s| s.saturating_mul(1000))
        .filter(|reset| reset.saturating_add(STALE_RESET_MS) > last_refresh)
        .min()
}

fn next_refresh_at(value: &Value, now: u64, last_refresh: u64) -> u64 {
    let regular = last_refresh.saturating_add(REFRESH_MS);
    let Some(reset_ms) = earliest_reset_ms(value, last_refresh) else {
        return regular;
    };
    if reset_ms <= now {
        return last_refresh.saturating_add(EXPIRED_RETRY_MS).min(regular);
    }
    reset_ms.saturating_add(RESET_GRACE_MS).min(regular)
}

fn sleep_until_next(active: bool, next_at: u64) {
    let wait = if active {
        Duration::from_millis(next_at.saturating_sub(crate::now_ms()).max(1))
    } else {
        Duration::from_secs(1800)
    };
    let (mutex, cvar) = wake();
    let mut guard = lock(mutex);
    if !*guard {
        let (g, _) = cvar
            .wait_timeout_while(guard, wait, |woken| !*woken)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard = g;
    }
    *guard = false;
}

pub fn start(peers: Vec<String>) -> Cache {
    let initial = load_initial();
    let initial_updated = initial["updated_at"].as_u64().unwrap_or(0).min(crate::now_ms());
    let cache = Arc::new(Mutex::new(initial));
    let shared = cache.clone();
    let _ = std::thread::Builder::new().name("quota".into()).spawn(move || {
        let mut last_refresh = initial_updated;
        let mut http = None;
        loop {
            let now = crate::now_ms();
            let demanded = LAST_DEMAND.load(Ordering::Relaxed);
            let active = demanded > 0 && now.saturating_sub(demanded) < IDLE_CUTOFF_MS;
            let due_at = next_refresh_at(&lock(&shared), now, last_refresh);
            let asked = ASKED.swap(false, Ordering::Relaxed);
            if asked || ((active || last_refresh == 0) && now >= due_at) {
                refresh_once(&shared, &peers, &mut http);
                last_refresh = crate::now_ms();
            }
            let next_at = next_refresh_at(&lock(&shared), crate::now_ms(), last_refresh);
            sleep_until_next(active, next_at);
        }
    });
    cache
}
fn valid(v: &Value) -> bool {
    v["accounts"].as_array().is_some_and(|a| a.len() <= 32) && v["updated_at"].as_u64().is_some()
}
fn retain_on_failure(previous: &Value, mut next: Value) -> Value {
    if let Some(shared) = previous.get("shared_accounts") {
        next["shared_accounts"] = shared.clone();
    }
    if let Some(accounts) = next["accounts"].as_array_mut() {
        for account in accounts {
            if account["error"].is_string()
                && account["windows"].as_array().is_some_and(Vec::is_empty)
                && let Some(old) = previous["accounts"].as_array().and_then(|a| {
                    a.iter().find(|old| {
                        old["id"] == account["id"] && old["windows"].as_array().is_some_and(|w| !w.is_empty())
                    })
                })
            {
                let error = account["error"].clone();
                *account = old.clone();
                account["error"] = error;
            }
        }
    }
    next
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SharedWindow {
    label: String,
    remaining: f64,
    #[serde(alias = "resetsAt")]
    resets_at: Option<u64>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct SharedAccount {
    id: String,
    provider: String,
    windows: Vec<SharedWindow>,
    banked: Option<u64>,
    #[serde(default, alias = "bankedExpiresAt")]
    banked_expires_at: Option<u64>,
    #[serde(default, alias = "bankedExpiries")]
    banked_expiries: Vec<Option<u64>>,
    #[serde(alias = "updatedAt")]
    updated_at: u64,
    error: Option<String>,
}
const PROVIDERS: [&str; 4] = ["codex", "claude", "google", "go"];

fn parse_account(value: &Value) -> Result<SharedAccount, String> {
    if !value.is_object() {
        return Err("invalid quota account: not a JSON object".into());
    }
    let a: SharedAccount = serde_json::from_value(value.clone()).map_err(|e| format!("invalid quota account: {e}"))?;
    if !PROVIDERS.contains(&a.provider.as_str()) {
        return Err(format!("provider must be one of {}", PROVIDERS.join(", ")));
    }
    if a.id.len() > 100
        || a.windows.len() > 32
        || a.banked_expiries.len() > 1000
        || a.windows
            .iter()
            .any(|w| w.label.len() > 100 || !w.remaining.is_finite() || !(0.0..=100.0).contains(&w.remaining))
    {
        return Err("invalid quota account: a value is out of range".into());
    }
    Ok(a)
}

/// Whether a dashboard can show the account. It refuses all of a host's for one that it cannot.
pub fn check_account(value: &Value) -> Result<(), String> {
    parse_account(value).map(drop)
}

fn sanitized(value: &Value) -> Option<Value> {
    let mut a = parse_account(value).ok()?;
    // Browsers relay "no error" as an empty string; rank it like a peer's null.
    a.error = a.error.filter(|e| !e.is_empty());
    serde_json::to_value(a).ok()
}
fn usable(a: &Value, now: u64) -> bool {
    a["windows"].as_array().is_some_and(|windows| {
        windows
            .iter()
            .any(|w| w["resets_at"].is_null() || w["resets_at"].as_u64().is_some_and(|s| s.saturating_mul(1000) > now))
    })
}
fn better(new: &Value, old: &Value, now: u64) -> bool {
    let rank = |a: &Value| {
        (
            usable(a, now),
            // A reading that is kept after a failed refresh may still be the latest one.
            usable(a, now) || a["error"].is_null(),
            // One from a clock that runs ahead would outlast all that are right.
            a["updated_at"]
                .as_u64()
                .filter(|&at| at <= now + CLOCK_SKEW_MS)
                .unwrap_or(0),
        )
    };
    rank(new) > rank(old)
}
pub fn merge_shared(current: &mut Value, incoming: &Value) -> bool {
    let now = crate::now_ms();
    let mut accounts = std::collections::BTreeMap::<String, Value>::new();
    for value in current["shared_accounts"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(incoming["accounts"].as_array().into_iter().flatten())
        .chain(incoming["shared_accounts"].as_array().into_iter().flatten())
    {
        let Some(a) = sanitized(value) else { continue };
        let Some(id) = a["id"].as_str().map(str::to_owned) else {
            continue;
        };
        if accounts.get(&id).is_none_or(|old| better(&a, old, now)) {
            accounts.insert(id, a);
        }
    }
    let next = Value::Array(accounts.into_values().take(32).collect());
    if current.get("shared_accounts") == Some(&next)
        || (next.as_array().is_some_and(Vec::is_empty) && current.get("shared_accounts").is_none())
    {
        return false;
    }
    current["shared_accounts"] = next;
    true
}
pub fn remember(cache: &Cache, incoming: &Value) {
    let changed = {
        let mut current = lock(cache);
        merge_shared(&mut current, incoming)
    };
    if changed {
        persist(cache);
    }
}
fn persist(cache: &Cache) {
    let path = crate::state_file("quotas.json");
    // Every write is serialized so HTTP cache uploads and provider refreshes cannot race.
    static WRITE: Mutex<()> = Mutex::new(());
    let _guard = lock(&WRITE);
    if let Ok(bytes) = serde_json::to_vec(&*lock(cache)) {
        let _ = write_atomic(&path, &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_quota_metadata_survives_local_refresh_and_rejects_failed_or_sensitive_replacements() {
        let mut current = json!({"accounts":[],"updated_at":1});
        let account = json!({"id":"google:one","provider":"google","windows":[{"label":"7d","remaining":50,"resetsAt":null}],"banked":null,"bankedExpiries":[],"updatedAt":100,"error":null,"access_token":"never retain"});
        assert!(merge_shared(&mut current, &json!({"accounts":[account]})));
        assert_eq!(current["accounts"], json!([]));
        assert_eq!(current["shared_accounts"][0]["updated_at"], 100);
        assert!(current["shared_accounts"][0].get("access_token").is_none());
        let mut failed = account.clone();
        failed["windows"] = json!([]);
        failed["updatedAt"] = json!(200);
        failed["error"] = json!("usage unavailable");
        assert!(!merge_shared(&mut current, &json!({"accounts":[failed]})));
        assert_eq!(current["shared_accounts"][0]["updated_at"], 100);
        let next = retain_on_failure(&current, json!({"accounts":[],"updated_at":300}));
        assert_eq!(next["shared_accounts"], current["shared_accounts"]);
        let mut malformed = account.clone();
        malformed["windows"][0]["remaining"] = json!(101);
        assert!(sanitized(&malformed).is_none());
        // A browser's newer copy (error: "") replaces an older peer record of the same account.
        let mut relayed = account.clone();
        relayed["error"] = json!("");
        relayed["updatedAt"] = json!(300);
        assert!(merge_shared(&mut current, &json!({"accounts":[relayed]})));
        assert_eq!(current["shared_accounts"][0]["updated_at"], 300);
        assert!(current["shared_accounts"][0]["error"].is_null());
    }
    #[test]
    fn failed_refresh_keeps_last_good_windows_and_original_data_time() {
        let old = json!({"accounts":[{"id":"one","windows":[{"remaining":40}],"updated_at":10,"error":null}],"updated_at":10});
        let failed =
            json!({"accounts":[{"id":"one","windows":[],"updated_at":20,"error":"usage unavailable"}],"updated_at":20});
        let result = retain_on_failure(&old, failed);
        assert_eq!(result["accounts"][0]["windows"][0]["remaining"], 40);
        assert_eq!(result["accounts"][0]["updated_at"], 10);
        assert_eq!(result["accounts"][0]["error"], "usage unavailable");
        let fresh = json!({"accounts":[{"id":"one","windows":[{"remaining":30}],"updated_at":30,"error":null}],"updated_at":30});
        assert_eq!(retain_on_failure(&result, fresh.clone()), fresh);
        let other =
            json!({"accounts":[{"id":"two","windows":[],"updated_at":40,"error":"usage unavailable"}],"updated_at":40});
        assert_eq!(retain_on_failure(&result, other.clone()), other);
    }
    #[test]
    fn refresh_schedules_right_after_window_reset_and_retries_expired() {
        let last = 1_000_000;
        let far = json!({"accounts":[{"windows":[{"resets_at": 2_000}]}]});
        assert_eq!(next_refresh_at(&far, last + 1_000, last), last + REFRESH_MS);
        let soon = json!({"accounts":[{"windows":[{"resets_at": 1_120}]}]});
        assert_eq!(next_refresh_at(&soon, last + 1_000, last), 1_120_000 + RESET_GRACE_MS);
        let expired = json!({"accounts":[{"windows":[{"resets_at": 1_050}]}]});
        assert_eq!(next_refresh_at(&expired, 1_060_000, last), last + EXPIRED_RETRY_MS);
        let stuck = json!({"accounts":[{"windows":[{"resets_at": 600}, {"resets_at": 1_120}]}]});
        assert_eq!(
            next_refresh_at(&stuck, last + 1_000, last),
            1_120_000 + RESET_GRACE_MS,
            "a reset that stays in the past is not asked about each minute"
        );
        let errored_expired = json!({"accounts":[{"error":"usage unavailable","windows":[{"resets_at": 1_050}]}]});
        assert_eq!(next_refresh_at(&errored_expired, 1_060_000, last), last + REFRESH_MS);
    }

    #[test]
    fn a_clock_that_runs_ahead_does_not_freeze_the_figures() {
        let now = crate::now_ms();
        let reading = |at: u64, left: f64| {
            json!({"accounts": [{"id": "codex:a", "provider": "codex", "banked": null, "updated_at": at, "error": null,
                "windows": [{"label": "7d", "remaining": left, "resets_at": now / 1000 + 500_000}]}]})
        };
        let mut shared = json!({"accounts": [], "updated_at": 1});
        merge_shared(&mut shared, &reading(now + 86_400_000, 90.0));
        merge_shared(&mut shared, &reading(now, 3.0));
        assert_eq!(shared["shared_accounts"][0]["windows"][0]["remaining"], 3.0);
    }
}
