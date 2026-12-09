//! macOS host load readers: Mach host statistics, `sysctl`, and IOKit for the GPU.

use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;

fn host() -> libc::mach_port_t {
    // One send right for the daemon lifetime.
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    *HOST.get_or_init(|| unsafe { mach_host_self() })
}

pub fn mem_total() -> u64 {
    sysctl_u64("hw.memsize").unwrap_or(0)
}

// user, system, idle, nice: wrapping 32-bit counters, differenced with wrapping_sub
pub fn cpu_ticks() -> Option<[u32; 4]> {
    let mut info = libc::host_cpu_load_info { cpu_ticks: [0; 4] };
    let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
    let rc = unsafe {
        libc::host_statistics(
            host(),
            libc::HOST_CPU_LOAD_INFO,
            &mut info as *mut _ as *mut i32,
            &mut count,
        )
    };
    (rc == 0).then_some(info.cpu_ticks)
}

/// Activity Monitor's "Memory Used": app memory + wired + compressed.
pub fn memory_used() -> Option<u64> {
    let mut vm: libc::vm_statistics64 = unsafe { std::mem::zeroed() };
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let rc =
        unsafe { libc::host_statistics64(host(), libc::HOST_VM_INFO64, &mut vm as *mut _ as *mut i32, &mut count) };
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

pub fn gpu_utilization() -> Option<f32> {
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
