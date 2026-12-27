//! One-hour, 5-second host load history (720 samples), persisted in a bounded JSONL journal.
//! One thread wakes every 5 s for a few kernel/IOKit calls (macOS) or `/proc` reads (Linux); no subprocesses.
use crate::fs_util::{lock, write_atomic_private};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

#[cfg(target_os = "linux")]
#[path = "metrics/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "metrics/macos.rs"]
mod sys;

pub const INTERVAL: Duration = Duration::from_secs(5);
const IDLE_INTERVAL: Duration = Duration::from_secs(60);
const IDLE_FLUSH_BATCH: usize = 10;
const IDLE_CUTOFF_MS: u64 = 5 * 60_000;
const FLUSH_BATCH: usize = 6;
const CAPACITY: usize = 720;
const RECENT_MS: u64 = 5 * 60_000;
static LAST_DEMAND: AtomicU64 = AtomicU64::new(0);
static WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn wake() -> &'static (Mutex<bool>, Condvar) {
    WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

/// Records dashboard demand so metrics stay at 5s + GPU when active and back off when idle.
pub fn touch() {
    let was_idle = is_idle();
    LAST_DEMAND.store(crate::now_ms(), Ordering::Relaxed);
    if was_idle {
        let (mutex, cvar) = wake();
        *lock(mutex) = true;
        cvar.notify_all();
    }
}

fn sleep_interval(wait: Duration) {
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

fn is_idle() -> bool {
    let last = LAST_DEMAND.load(Ordering::Relaxed);
    last == 0 || crate::now_ms().saturating_sub(last) > IDLE_CUTOFF_MS
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Sample {
    pub seq: u64,
    pub at: u64, // unix ms
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    pub mem: Option<f32>,
}
#[derive(Default)]
struct History {
    seq: u64,
    samples: VecDeque<Sample>,
    mem_total: u64,
}
fn history() -> &'static Mutex<History> {
    static H: OnceLock<Mutex<History>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(History::default()))
}

#[derive(Serialize)]
struct Disk {
    available: u64,
    total: u64,
}

// Report the filesystem backing the user's home, excluding blocks reserved for root.
fn disk_space(path: &Path) -> Option<Disk> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is NUL-terminated and statvfs initializes the output on success.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return None;
        }
        stat.assume_init()
    };
    disk_bytes(stat.f_frsize, stat.f_blocks, stat.f_bavail)
}

// libc block counts and block sizes differ in width across macOS and Linux.
fn disk_bytes(unit: impl Into<u64>, blocks: impl Into<u64>, free: impl Into<u64>) -> Option<Disk> {
    let unit = unit.into();
    let total = unit.checked_mul(blocks.into())?;
    let available = unit.checked_mul(free.into())?;
    (total > 0 && available <= total).then_some(Disk { available, total })
}

/// Samples newer than `since` (all retained samples when 0), plus capacity info.
pub fn since(since: u64) -> serde_json::Value {
    let disk = std::env::home_dir().and_then(|home| disk_space(&home));
    let h = lock(history());
    let samples: Vec<_> = h.samples.iter().filter(|s| s.seq > since).collect();
    serde_json::json!({ "interval_ms": INTERVAL.as_millis() as u64, "capacity": CAPACITY,
        "mem_total": h.mem_total, "disk": disk, "samples": samples })
}

/// The mean of the last minutes: a single sample swings too much to judge a machine by.
fn recent_cpu(samples: &VecDeque<Sample>, now: u64) -> Option<f32> {
    let recent = samples.iter().filter(|s| now.saturating_sub(s.at) <= RECENT_MS);
    let (sum, count) = recent
        .filter_map(|s| s.cpu)
        .fold((0.0, 0.0), |(sum, n), cpu| (sum + cpu, n + 1.0));
    (count > 0.0).then_some(sum / count)
}

/// What this machine is and how much of it is free, for whoever shares out work.
pub fn capacity() -> serde_json::Value {
    let disk = std::env::home_dir().and_then(|home| disk_space(&home));
    let now = crate::now_ms();
    let h = lock(history());
    let latest = h.samples.back().filter(|s| now.saturating_sub(s.at) <= RECENT_MS);
    serde_json::json!({ "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
        "cores": std::thread::available_parallelism().ok(), "cpu": recent_cpu(&h.samples, now),
        "mem": latest.and_then(|s| s.mem), "mem_total": h.mem_total, "disk": disk })
}

fn retain_recent(samples: &mut VecDeque<Sample>, now: u64) {
    samples.retain(|s| s.at > now.saturating_sub(3_600_000) && s.at <= now.saturating_add(5000));
    while samples.len() > CAPACITY {
        samples.pop_front();
    }
}
fn read_history(path: &Path, now: u64) -> std::io::Result<History> {
    let mut text = String::new();
    std::fs::File::open(path)?.take(512 * 1024).read_to_string(&mut text)?;
    let mut samples: Vec<Sample> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Sample>(line).ok())
        .filter(|s| {
            s.seq < 9_007_199_254_740_991
                && [s.cpu, s.gpu, s.mem]
                    .iter()
                    .all(|v| v.is_none_or(|v| v.is_finite() && (0.0..=100.0).contains(&v)))
        })
        .collect();
    samples.sort_by_key(|s| s.seq);
    samples.dedup_by_key(|s| s.seq);
    let mut h = History {
        samples: samples.into(),
        ..History::default()
    };
    retain_recent(&mut h.samples, now);
    h.seq = h.samples.back().map(|s| s.seq).unwrap_or(0).max(now);
    Ok(h)
}
fn encode_samples<'a>(samples: impl ExactSizeIterator<Item = &'a Sample>) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(samples.len() * 80);
    for sample in samples {
        serde_json::to_writer(&mut buf, sample)?;
        buf.push(b'\n');
    }
    Ok(buf)
}
fn compact(path: &Path, samples: &VecDeque<Sample>) -> std::io::Result<()> {
    let buf = encode_samples(samples.iter())?;
    write_atomic_private(path, &buf)
}
fn append_batch(path: &Path, samples: &[Sample]) -> std::io::Result<()> {
    if samples.is_empty() {
        return Ok(());
    }
    let buf = encode_samples(samples.iter())?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?
        .write_all(&buf)
}

fn cpu_percent(previous: Option<[u32; 4]>, now: Option<[u32; 4]>) -> Option<f32> {
    let (a, b) = (previous?, now?);
    // The counters wrap around. A small step back is Linux correcting its time spent waiting.
    let d = |i: usize| match b[i].wrapping_sub(a[i]) {
        0x8000_0000.. => 0,
        ticks => u64::from(ticks),
    };
    let busy = d(0) + d(1) + d(3);
    let total = busy + d(2);
    (total > 0).then(|| (busy as f32 * 100.0 / total as f32).clamp(0.0, 100.0))
}

fn record_sample(
    cpu: Option<f32>,
    gpu: Option<f32>,
    mem: Option<f32>,
    written: &mut usize,
) -> (Sample, Option<VecDeque<Sample>>) {
    let at = crate::now_ms();
    let mut h = lock(history());
    h.seq = h.seq.saturating_add(1).max(at);
    let sample = Sample {
        seq: h.seq,
        at,
        cpu,
        gpu,
        mem,
    };
    if h.samples.len() == CAPACITY {
        h.samples.pop_front();
    }
    h.samples.push_back(sample);
    retain_recent(&mut h.samples, at);
    *written += 1;
    let snapshot = if *written >= CAPACITY {
        *written = 0;
        Some(h.samples.clone())
    } else {
        None
    };
    (sample, snapshot)
}

fn flush_journal(
    path: &Path,
    snapshot: Option<VecDeque<Sample>>,
    pending: &mut Vec<Sample>,
    batch: usize,
    save_failed: &mut bool,
) {
    // Batch disk appends (every 30s active, every sample idle); rewrite the bounded journal hourly.
    let result = if let Some(samples) = snapshot {
        pending.clear();
        compact(path, &samples)
    } else if pending.len() >= batch {
        let r = append_batch(path, pending);
        if r.is_ok() {
            pending.clear();
        }
        r
    } else {
        Ok(())
    };
    if let Err(e) = result {
        if !*save_failed {
            eprintln!("overlord: metrics save: {e}");
        }
        *save_failed = true;
    } else {
        *save_failed = false;
    }
}

fn collector_loop(path: std::path::PathBuf) {
    let mem_total = sys::mem_total();
    lock(history()).mem_total = mem_total;
    let mut previous = sys::cpu_ticks();
    let mut written = 0usize;
    let mut pending: Vec<Sample> = Vec::with_capacity(FLUSH_BATCH);
    let mut save_failed = false;
    loop {
        sleep_interval(if is_idle() { IDLE_INTERVAL } else { INTERVAL });
        let idle = is_idle();
        let now = sys::cpu_ticks();
        let cpu = cpu_percent(previous, now);
        previous = now;
        let mem = sys::memory_used()
            .filter(|_| mem_total > 0)
            .map(|u| ((u as f64 * 100.0 / mem_total as f64) as f32).clamp(0.0, 100.0));
        // The GPU query can be slow (IOKit): run it only while active and before taking the lock.
        let gpu = (!idle).then(sys::gpu_utilization).flatten();
        let (sample, snapshot) = record_sample(cpu, gpu, mem, &mut written);
        pending.push(sample);
        flush_journal(
            &path,
            snapshot,
            &mut pending,
            if idle { IDLE_FLUSH_BATCH } else { FLUSH_BATCH },
            &mut save_failed,
        );
    }
}

pub fn start() {
    let path = crate::state_file("metrics.jsonl");
    match read_history(&path, crate::now_ms()) {
        Ok(h) => *lock(history()) = h,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("overlord: metrics restore: {e}"),
    }
    // Repair torn tail records and remove expired history before appending.
    if let Err(e) = compact(&path, &lock(history()).samples) {
        eprintln!("overlord: metrics save: {e}");
    }
    let _ = std::thread::Builder::new()
        .name("metrics".into())
        .stack_size(256 * 1024)
        .spawn(move || collector_loop(path));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_space_is_current_metadata_only() {
        let disk = disk_space(Path::new("/")).unwrap();
        assert!(disk.total > 0 && disk.available <= disk.total);
        assert!(disk_space(Path::new("/dev/null/missing")).is_none());
        let response = since(u64::MAX);
        assert!(response["samples"].as_array().unwrap().is_empty());
        assert!(response["disk"]["total"].as_u64().is_some_and(|size| size > 0));
        assert!(response["disk"]["available"].is_u64());
    }

    fn make_sample(seq: u64, at: u64) -> Sample {
        Sample {
            seq,
            at,
            cpu: Some(12.0),
            gpu: None,
            mem: Some(50.0),
        }
    }

    #[test]
    fn journal_restores_recent_samples_and_repairs_torn_records() {
        let dir = std::env::temp_dir().join(format!("overlord-metrics-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("metrics.jsonl");
        let now = 10_000_000;
        compact(
            &path,
            &VecDeque::from([make_sample(1, now - 3_600_001), make_sample(2, now - 10_000)]),
        )
        .unwrap();
        append_batch(&path, &[make_sample(3, now - 5_000)]).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{broken")
            .unwrap();
        let restored = read_history(&path, now).unwrap();
        assert_eq!(restored.samples.iter().map(|s| s.seq).collect::<Vec<_>>(), vec![2, 3]);
        assert!(restored.seq >= now);
        compact(&path, &restored.samples).unwrap();
        append_batch(&path, &[make_sample(now + 1, now)]).unwrap();
        let again = read_history(&path, now).unwrap();
        assert_eq!(again.samples.len(), 3);
        assert_eq!(again.samples.back().unwrap().seq, now + 1);
        assert_eq!(again.samples.front().unwrap().cpu, Some(12.0));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn journal_bounds_capacity_and_expiry() {
        let dir = std::env::temp_dir().join(format!("overlord-metrics-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("metrics.jsonl");
        let now = 10_000_000;
        let many: VecDeque<_> = (0..800).map(|i| make_sample(i + 1, now - 800 + i)).collect();
        compact(&path, &many).unwrap();
        assert_eq!(read_history(&path, now).unwrap().samples.len(), CAPACITY);
        assert!(read_history(&path, now + 3_600_001).unwrap().samples.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_load_of_a_machine_is_the_mean_of_the_last_minutes() {
        let now = 10_000_000;
        let mut samples = VecDeque::from([make_sample(1, now - RECENT_MS - 1), make_sample(2, now - 60_000)]);
        samples[0].cpu = Some(99.0);
        samples.push_back(Sample {
            cpu: Some(36.0),
            ..make_sample(3, now)
        });
        assert_eq!(recent_cpu(&samples, now), Some(24.0));
        assert_eq!(recent_cpu(&samples, now + 2 * RECENT_MS), None);
        let here = capacity();
        assert!(here["cores"].as_u64().is_some_and(|n| n > 0) && here["disk"]["available"].is_u64());
    }

    #[test]
    fn touch_wakes_idle_collector_sleep_immediately() {
        LAST_DEMAND.store(0, Ordering::Relaxed);
        *lock(&wake().0) = false;
        let started = std::time::Instant::now();
        let handle = std::thread::spawn(|| sleep_interval(IDLE_INTERVAL));
        std::thread::sleep(Duration::from_millis(20));
        touch();
        handle.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_step_back_of_the_idle_time_does_not_hide_the_load() {
        let load = cpu_percent(Some([1000, 0, 5000, 0]), Some([1800, 0, 4999, 0]));
        assert_eq!(load, Some(100.0));
        let wrapped = cpu_percent(Some([u32::MAX, 0, 0, 0]), Some([99, 0, 100, 0]));
        assert_eq!(wrapped, Some(50.0));
    }
}
