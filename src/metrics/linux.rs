//! Linux host load readers over `/proc` and `/sys`.

/// user, system (with irq/softirq/steal), idle (with iowait), nice from the
/// aggregate `cpu` line; truncated to the wrapping 32-bit counters the caller differences.
fn parse_cpu_ticks(stat: &str) -> Option<[u32; 4]> {
    let mut fields = stat.lines().next()?.strip_prefix("cpu ")?.split_ascii_whitespace();
    let mut next = || fields.next().and_then(|v| v.parse::<u64>().ok());
    let (user, nice, system, idle) = (next()?, next()?, next()?, next()?);
    let (iowait, irq, softirq, steal) = (
        next().unwrap_or(0),
        next().unwrap_or(0),
        next().unwrap_or(0),
        next().unwrap_or(0),
    );
    Some([
        user as u32,
        (system + irq + softirq + steal) as u32,
        (idle + iowait) as u32,
        nice as u32,
    ])
}

pub fn cpu_ticks() -> Option<[u32; 4]> {
    parse_cpu_ticks(&std::fs::read_to_string("/proc/stat").ok()?)
}

/// A `/proc/meminfo` value in bytes.
fn meminfo_bytes(meminfo: &str, key: &str) -> Option<u64> {
    let rest = meminfo.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))?;
    let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kib.checked_mul(1024)
}

pub fn mem_total() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| meminfo_bytes(&m, "MemTotal"))
        .unwrap_or(0)
}

/// Total minus what the kernel estimates is available without swapping, as `free` reports "used".
pub fn memory_used() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    meminfo_bytes(&meminfo, "MemTotal")?.checked_sub(meminfo_bytes(&meminfo, "MemAvailable")?)
}

/// Busiest GPU among drivers that publish `gpu_busy_percent` in sysfs (amdgpu).
/// Others (NVIDIA, Intel) need a vendor library or a subprocess and report none.
pub fn gpu_utilization() -> Option<f32> {
    std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter_map(|card| std::fs::read_to_string(card.path().join("device/gpu_busy_percent")).ok())
        .filter_map(|v| v.trim().parse::<f32>().ok())
        .map(|v| v.clamp(0.0, 100.0))
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsers() {
        let stat = "cpu  100 5 30 800 20 3 2 1 0 0\ncpu0 1 2 3 4\n";
        assert_eq!(parse_cpu_ticks(stat), Some([100, 36, 820, 5]));
        assert_eq!(parse_cpu_ticks("cpu  1 2 3 4\n"), Some([1, 3, 4, 2]));
        assert_eq!(parse_cpu_ticks("cpu0 1 2 3 4\n"), None);
        assert_eq!(parse_cpu_ticks("cpu  1 2 x 4\n"), None);
        let meminfo = "MemTotal:       16000 kB\nMemFree:         1000 kB\nMemAvailable:    6000 kB\n";
        assert_eq!(meminfo_bytes(meminfo, "MemTotal"), Some(16000 * 1024));
        assert_eq!(meminfo_bytes(meminfo, "MemAvailable"), Some(6000 * 1024));
        assert_eq!(meminfo_bytes(meminfo, "Mem"), None);
        assert_eq!(meminfo_bytes("MemTotal: lots kB\n", "MemTotal"), None);
    }

    #[test]
    fn readers() {
        assert!(cpu_ticks().is_some());
        let used = memory_used().unwrap();
        assert!(used > 0 && used < mem_total());
        if let Some(g) = gpu_utilization() {
            assert!((0.0..=100.0).contains(&g));
        }
    }
}
