use crate::fs_util::{lock, write_atomic};
use crate::{live::Target, tmux};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::Mutex;

use super::geometry::Geometry;
use super::restore::restore;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Lease {
    pub(super) owner: String,
    pub(super) pane: String,
    #[serde(default)]
    pub(super) session: String,
    #[serde(default)]
    pub(super) sticky: bool,
    #[serde(default)]
    pub(super) last_touched: u64,
    /// Its window is being sized, or is still to be restored since tmux did not answer.
    #[serde(default)]
    pub(super) due: bool,
    /// The size it is being given: it has this one or still that of `applied` if tmux stopped to answer.
    #[serde(default)]
    pub(super) wanted: (u32, u32),
    pub(super) original: Geometry,
    pub(super) applied: Geometry,
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) viewers: HashMap<String, Target>,
    pub(super) viewer_order: HashMap<String, u64>,
    pub(super) next_viewer: u64,
    pub(super) retired: HashSet<String>,
    pub(super) windows: HashMap<String, Lease>,
    pub(super) watcher_running: bool,
}

#[cfg(test)]
pub(super) fn registry() -> &'static Mutex<Registry> {
    thread_local!(static REGISTRY: &'static Mutex<Registry> = Box::leak(Box::default()));
    REGISTRY.with(|r| *r)
}

#[cfg(not(test))]
pub(super) fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: std::sync::OnceLock<Mutex<Registry>> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

pub(super) fn journal() -> std::path::PathBuf {
    crate::state_file("viewports.json")
}

pub(super) fn save(r: &Registry) -> Result<(), String> {
    let p = journal();
    let leases: Vec<_> = r.windows.values().collect();
    let payload = serde_json::to_vec(&leases).map_err(|e| e.to_string())?;
    write_atomic(&p, &payload).map_err(|e| e.to_string())
}

pub fn target(viewer: &str) -> Result<Target, String> {
    let target = lock(registry()).viewers.get(viewer).ok_or("viewer expired")?.clone();
    if !target.alive() {
        return Err("pane ended".into());
    }
    Ok(target)
}

pub fn is_active(viewer: &str) -> bool {
    lock(registry()).viewers.contains_key(viewer)
}

pub struct Viewer(pub String);
impl Viewer {
    pub fn new(target: &Target) -> Result<Self, String> {
        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        let id = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let mut r = lock(registry());
        r.next_viewer += 1;
        let order = r.next_viewer;
        r.viewer_order.insert(id.clone(), order);
        r.viewers.insert(id.clone(), target.clone());
        Ok(Self(id))
    }
}

fn spawn_grace_release(id: String) {
    let _ = std::thread::Builder::new()
        .name("viewport-grace".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let mut r = lock(registry());
            let still_ephemeral = r.windows.values().any(|l| l.owner == id && !l.sticky);
            if still_ephemeral {
                release_locked(&mut r, &id);
            }
        });
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let mut r = lock(registry());
        let has_ephemeral_lease = r.windows.values().any(|l| l.owner == self.0 && !l.sticky);
        let target = r.viewers.remove(&self.0);
        r.viewer_order.remove(&self.0);
        r.retired.remove(&self.0);
        drop(r);
        crate::pointer::cleanup_target(&self.0, target);
        // Keep the tmux size for a short grace window after an unexpected stream
        // drop so a fast reconnect inherits the lease without layout thrashing.
        // Sticky leases stay alive across pane switches until the user leaves Overlord
        // or presses a key on a real tmux client; explicit closes already restored.
        if has_ephemeral_lease {
            spawn_grace_release(self.0.clone());
        }
    }
}

/// Restores these windows. One that tmux gives no answer about is tried again later, or it
/// would stay at the size of a phone.
pub(super) fn reclaim_leases(r: &mut Registry, keys: Vec<String>, context: &str, retire_active: bool) {
    for key in keys {
        if let Some(mut lease) = r.windows.remove(&key) {
            if retire_active && r.viewers.contains_key(&lease.owner) {
                r.retired.insert(lease.owner.clone());
            }
            if let Err(e) = restore(&lease) {
                eprintln!("overlord: {context}: {e}");
                if tmux::unanswered(&e) {
                    lease.due = true;
                    r.windows.insert(key, lease);
                    ensure_activity_watcher(r);
                }
            }
        }
    }
    if let Err(e) = save(r) {
        eprintln!("overlord: viewport journal: {e}");
    }
}

pub(super) fn release_locked(r: &mut Registry, id: &str) {
    let keys: Vec<_> = r
        .windows
        .iter()
        .filter(|(_, l)| l.owner == id)
        .map(|(k, _)| k.clone())
        .collect();
    reclaim_leases(r, keys, "viewport restore", false);
}

pub(super) fn release_all_leases(r: &mut Registry, viewer: &str) {
    let keys: Vec<_> = r
        .windows
        .iter()
        .filter(|(_, l)| l.owner == viewer || !r.viewers.contains_key(&l.owner))
        .map(|(k, _)| k.clone())
        .collect();
    reclaim_leases(r, keys, "viewport restore", false);
}

pub(super) fn release_or_stick_viewer(r: &mut Registry, viewer: &str, keep_size: bool) {
    if keep_size {
        let now = crate::now_ms();
        for lease in r.windows.values_mut() {
            if lease.owner == viewer {
                lease.sticky = true;
                lease.last_touched = now;
            }
        }
        if let Err(e) = save(r) {
            eprintln!("overlord: viewport journal: {e}");
        }
    } else {
        release_locked(r, viewer);
    }
}

pub(super) fn release_window_leases(r: &mut Registry, windows: &[&str]) -> Result<bool, String> {
    // Release any active or grace-period viewport leases on affected windows so
    // moving panes works even while a terminal viewer is open (e.g. on iPad/desktop).
    let mut restored = false;
    for &win in windows {
        if let Some(lease) = r.windows.remove(win) {
            if let Err(e) = restore(&lease) {
                r.windows.insert(win.to_string(), lease);
                return Err(e);
            }
            if r.viewers.contains_key(&lease.owner) {
                r.retired.insert(lease.owner.clone());
            }
            crate::live::close(&lease.owner);
            restored = true;
        }
    }
    if restored {
        save(r)?;
    }
    Ok(restored)
}

pub(super) fn suspend_window_lease(r: &mut Registry, window: &str) -> Option<Lease> {
    let lease = r.windows.get(window)?.clone();
    reclaim_leases(r, vec![window.to_string()], "viewport restore", false);
    Some(lease)
}

/// When each client was last typed into, with its session and the window it shows.
fn client_activities() -> HashMap<String, (u64, [String; 2])> {
    let fmt = "#{client_name}\t#{client_flags}\t#{client_activity}\t#{session_id}\t#{window_id}";
    let Ok(out) = tmux::run(&["list-clients", "-F", fmt]) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for line in out.lines() {
        let f: Vec<_> = line.split('\t').collect();
        if f.len() != 5 || f[1].contains("control-mode") {
            continue;
        }
        if let Ok(ts) = f[2].parse::<u64>() {
            map.insert(f[0].to_string(), (ts, [f[3].to_string(), f[4].to_string()]));
        }
    }
    map
}

/// The sessions somebody types into, and the windows: sessions of one group share those.
pub(super) fn detect_active_sessions(seen: &mut HashMap<String, (u64, [String; 2])>) -> HashSet<String> {
    let now = client_activities();
    let mut active = HashSet::new();
    for (name, (ts, places)) in &now {
        if seen.get(name).is_some_and(|(prev, _)| ts > prev) {
            active.extend(places.iter().cloned());
        }
    }
    *seen = now;
    active
}

pub(super) fn handle_desktop_takeover(active_sessions: &HashSet<String>) -> bool {
    let mut r = lock(registry());
    let keys: Vec<_> = r
        .windows
        .iter()
        .filter(|(window, l)| {
            l.session.is_empty() || active_sessions.contains(&l.session) || active_sessions.contains(*window)
        })
        .map(|(k, _)| k.clone())
        .collect();
    reclaim_leases(&mut r, keys, "viewport desktop takeover", true);
    if r.windows.is_empty() {
        r.watcher_running = false;
        return true;
    }
    false
}

const STICKY_IDLE_MS: u64 = 1_800_000;

fn expire_idle_sticky_leases(r: &mut Registry) {
    let now = crate::now_ms();
    let stale: Vec<_> = r
        .windows
        .iter()
        .filter(|(_, l)| l.sticky && now.saturating_sub(l.last_touched) > STICKY_IDLE_MS)
        .map(|(k, _)| k.clone())
        .collect();
    if stale.is_empty() {
        return;
    }
    reclaim_leases(r, stale, "viewport sticky timeout", true);
}

pub(super) fn watcher_tick(no_clients: bool) -> Option<u64> {
    let mut r = lock(registry());
    if r.viewers.is_empty() {
        expire_idle_sticky_leases(&mut r);
    }
    let due: Vec<_> = r
        .windows
        .iter()
        .filter(|(_, l)| l.due)
        .map(|(k, _)| k.clone())
        .collect();
    if !due.is_empty() {
        reclaim_leases(&mut r, due, "viewport restore", false);
    }
    if r.windows.is_empty() {
        r.watcher_running = false;
        return None;
    }
    let delay = if r.viewers.is_empty() {
        15_000
    } else if no_clients {
        5_000
    } else {
        3_000
    };
    Some(delay)
}

fn run_activity_watcher() {
    let mut seen = client_activities();
    let mut delay = if seen.is_empty() { 5_000 } else { 3_000 };
    loop {
        std::thread::sleep(std::time::Duration::from_millis(delay));
        let Some(next_delay) = watcher_tick(seen.is_empty()) else {
            break;
        };
        delay = next_delay;
        let active_sessions = detect_active_sessions(&mut seen);
        if !active_sessions.is_empty() && handle_desktop_takeover(&active_sessions) {
            break;
        }
    }
}

/// Watches real (non-control-mode) tmux clients while any viewport lease is active.
/// As soon as the user presses a key on a desktop monitor or mosh session, restores
/// the leased windows of that session, and the one it shows, to their desktop layout / `window-size latest`.
pub(super) fn ensure_activity_watcher(r: &mut Registry) {
    if r.watcher_running {
        return;
    }
    r.watcher_running = true;
    let spawned = std::thread::Builder::new()
        .name("viewport-activity".into())
        .spawn(run_activity_watcher);
    if spawned.is_err() {
        r.watcher_running = false;
    }
}
