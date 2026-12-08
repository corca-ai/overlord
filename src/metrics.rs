//! One-hour, 5-second host load history (720 samples), persisted in a bounded JSONL journal.
//! One thread wakes every 5 s for a few kernel/IOKit calls; no subprocesses.
use crate::fs_util::{lock, write_atomic_private};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::{CString, c_char, c_void};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const INTERVAL: Duration = Duration::from_secs(5);
const IDLE_INTERVAL: Duration = Duration::from_secs(20);
const IDLE_CUTOFF_MS: u64 = 5 * 60_000;
const FLUSH_BATCH: usize = 6;
const CAPACITY: usize = 720;
static LAST_DEMAND: AtomicU64 = AtomicU64::new(0);

/// Records dashboard demand so metrics stay at 5s + GPU when active and back off when idle.
pub fn touch() {
    LAST_DEMAND.store(crate::now_ms(), Ordering::Relaxed);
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

/// Samples newer than `since` (all retained samples when 0), plus capacity info.
pub fn since(since: u64) -> serde_json::Value {
    let h = lock(history());
    let samples: Vec<_> = h.samples.iter().filter(|s| s.seq > since).collect();
    serde_json::json!({ "interval_ms": INTERVAL.as_millis() as u64, "capacity": CAPACITY,
        "mem_total": h.mem_total, "samples": samples })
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
    let d = |i: usize| u64::from(b[i].wrapping_sub(a[i]));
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
    let host = unsafe { mach_host_self() }; // one send right for the daemon lifetime
    let mem_total = sysctl_u64("hw.memsize").unwrap_or(0);
    lock(history()).mem_total = mem_total;
    let mut previous = cpu_ticks(host);
    let mut written = 0usize;
    let mut pending: Vec<Sample> = Vec::with_capacity(FLUSH_BATCH);
    let mut save_failed = false;
    loop {
        std::thread::sleep(if is_idle() { IDLE_INTERVAL } else { INTERVAL });
        let idle = is_idle();
        let now = cpu_ticks(host);
        let cpu = cpu_percent(previous, now);
        previous = now;
        let mem = memory_used(host)
            .filter(|_| mem_total > 0)
            .map(|u| ((u as f64 * 100.0 / mem_total as f64) as f32).clamp(0.0, 100.0));
        // IOKit can be slow: query it before taking the lock /api/metrics waits on.
        let gpu = gpu_utilization();
        let (sample, snapshot) = record_sample(cpu, gpu, mem, &mut written);
        pending.push(sample);
        flush_journal(
            &path,
            snapshot,
            &mut pending,
            if idle { 1 } else { FLUSH_BATCH },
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
        .spawn(move || collector_loop(path));
}

// user, system, idle, nice: wrapping 32-bit counters, differenced with wrapping_sub
fn cpu_ticks(host: libc::mach_port_t) -> Option<[u32; 4]> {
    let mut info = libc::host_cpu_load_info { cpu_ticks: [0; 4] };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    let rc = unsafe {
        libc::host_statistics(
            host,
            libc::HOST_CPU_LOAD_INFO,
            &mut info as *mut _ as *mut i32,
            &mut count,
        )
    };
    (rc == 0).then_some(info.cpu_ticks)
}

/// Activity Monitor's "Memory Used": app memory + wired + compressed.
fn memory_used(host: libc::mach_port_t) -> Option<u64> {
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let rc = unsafe { libc::host_statistics64(host, libc::HOST_VM_INFO64, &mut vm as *mut _ as *mut i32, &mut count) };
    if rc != 0 {
        return None;
    }
    let page = unsafe { libc::vm_page_size } as u64;
    let app = (vm.internal_page_count as u64).saturating_sub(vm.purgeable_count as u64);
    Some((app + vm.wire_count as u64 + vm.compressor_page_count as u64) * page)
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let name = CString::new(name).ok()?;
    let mut value = 0u64;
    let mut len = std::mem::size_of::<u64>();
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            &mut value as *mut _ as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (rc == 0).then_some(value)
}

// Minimal IOKit/CoreFoundation FFI: Apple Silicon reports GPU load as
// IOAccelerator PerformanceStatistics["Device Utilization %"] (no root needed).
type CFTypeRef = *const c_void;
// Declared here: libc's binding is deprecated in favor of an extra crate.
unsafe extern "C" {
    fn mach_host_self() -> libc::mach_port_t;
}
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, iter: *mut u32) -> i32;
    fn IOIteratorNext(iter: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: CFTypeRef, alloc: CFTypeRef, options: u32) -> CFTypeRef;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const c_char, encoding: u32) -> CFTypeRef;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: i64, out: *mut c_void) -> bool;
    fn CFGetTypeID(v: CFTypeRef) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFRelease(v: CFTypeRef);
}
fn cfstr(s: &std::ffi::CStr) -> CFTypeRef {
    unsafe { CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), 0x0800_0100) }
}
unsafe fn entry_gpu_utilization(entry: u32, stats: CFTypeRef, util: CFTypeRef) -> Option<f32> {
    let dict = unsafe { IORegistryEntryCreateCFProperty(entry, stats, std::ptr::null(), 0) };
    if dict.is_null() {
        return None;
    }
    let mut found = None;
    if unsafe { CFGetTypeID(dict) == CFDictionaryGetTypeID() } {
        let n = unsafe { CFDictionaryGetValue(dict, util) };
        let mut v = 0i64;
        if !n.is_null()
            && unsafe { CFGetTypeID(n) == CFNumberGetTypeID() }
            && unsafe { CFNumberGetValue(n, 4, &mut v as *mut _ as *mut c_void) }
        {
            found = Some(v.clamp(0, 100) as f32);
        }
    }
    unsafe { CFRelease(dict) };
    found
}

fn gpu_utilization() -> Option<f32> {
    static KEYS: OnceLock<(usize, usize)> = OnceLock::new();
    let (stats, util) = *KEYS.get_or_init(|| {
        (
            cfstr(c"PerformanceStatistics") as usize,
            cfstr(c"Device Utilization %") as usize,
        )
    });
    let mut iter = 0u32;
    let matching = unsafe { IOServiceMatching(c"IOAccelerator".as_ptr()) };
    if matching.is_null() || unsafe { IOServiceGetMatchingServices(0, matching, &mut iter) } != 0 {
        return None;
    }
    let mut best: Option<f32> = None;
    loop {
        let entry = unsafe { IOIteratorNext(iter) };
        if entry == 0 {
            break;
        }
        if let Some(val) = unsafe { entry_gpu_utilization(entry, stats as CFTypeRef, util as CFTypeRef) } {
            best = Some(best.unwrap_or(0.0).max(val));
        }
        unsafe { IOObjectRelease(entry) };
    }
    unsafe { IOObjectRelease(iter) };
    best
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn readers() {
        let host = unsafe { mach_host_self() };
        assert!(cpu_ticks(host).is_some());
        let total = sysctl_u64("hw.memsize").unwrap();
        let used = memory_used(host).unwrap();
        assert!(used > 0 && used < total);
        if let Some(g) = gpu_utilization() {
            assert!((0.0..=100.0).contains(&g));
        }
    }
}
