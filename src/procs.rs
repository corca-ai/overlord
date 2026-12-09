//! macOS process inspection via libproc/sysctl. No subprocesses are spawned.

use crate::fs_util::lock;
use std::collections::HashMap;
use std::ffi::CStr;
use std::mem::{size_of, zeroed};
use std::os::raw::{c_int, c_void};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Agy,
    Pi,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Agy => "agy",
            Agent::Pi => "pi",
        }
    }
}

pub struct BsdInfo {
    pub start_secs: u64,
}

pub fn bsd_info(pid: i32) -> Option<BsdInfo> {
    unsafe {
        let mut info: libc::proc_bsdinfo = zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as c_int;
        let n = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut c_void, size);
        if n != size {
            return None;
        }
        Some(BsdInfo {
            start_secs: info.pbi_start_tvsec,
        })
    }
}

pub fn children(pid: i32) -> Vec<i32> {
    let mut buf = [0 as c_int; 256];
    let count = unsafe {
        let n = libc::proc_listchildpids(
            pid,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * size_of::<c_int>()) as c_int,
        );
        if n <= 0 {
            return Vec::new();
        }
        // libproc returns a pid count; guard against implementations returning bytes.
        (n as usize).min(buf.len())
    };
    buf[..count].iter().copied().filter(|&p| p > 0).collect()
}

pub fn exe_path(pid: i32) -> Option<String> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    std::str::from_utf8(&buf[..n as usize]).ok().map(str::to_string)
}

pub fn cwd(pid: i32) -> Option<String> {
    unsafe {
        let mut info: libc::proc_vnodepathinfo = zeroed();
        let size = size_of::<libc::proc_vnodepathinfo>() as c_int;
        let n = libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut c_void,
            size,
        );
        if n != size {
            return None;
        }
        let p = info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char;
        let s = CStr::from_ptr(p).to_string_lossy().into_owned();
        if s.is_empty() { None } else { Some(s) }
    }
}

// sys/proc_info.h: proc_fileinfo followed by vnode_info_path.
#[repr(C)]
struct FileInfo {
    flags: u32,
    status: u32,
    offset: i64,
    kind: i32,
    guard: u32,
}

#[repr(C)]
struct VnodePath {
    file: FileInfo,
    vnode: libc::vnode_info_path,
}

unsafe fn vnode_path_matching(
    pid: i32,
    fd: &libc::proc_fdinfo,
    pred: &mut impl FnMut(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    if fd.proc_fdtype != libc::PROX_FDTYPE_VNODE as u32 {
        return None;
    }
    let mut info: VnodePath = unsafe { zeroed() };
    let size = size_of::<VnodePath>() as i32;
    if unsafe { libc::proc_pidfdinfo(pid, fd.proc_fd, 2, (&mut info as *mut VnodePath).cast(), size) } != size {
        return None;
    }
    let path = unsafe { CStr::from_ptr(info.vnode.vip_path.as_ptr().cast()) }.to_string_lossy();
    let p = std::path::Path::new(path.as_ref());
    (!path.is_empty() && pred(p)).then(|| p.to_path_buf())
}

/// Open regular-file paths matching `pred` via libproc; filters before allocating `PathBuf`.
pub fn open_files_matching(pid: i32, mut pred: impl FnMut(&std::path::Path) -> bool) -> Vec<std::path::PathBuf> {
    unsafe {
        let bytes = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0);
        if bytes <= 0 {
            return vec![];
        }
        let count = (bytes as usize / size_of::<libc::proc_fdinfo>() + 32).min(16384);
        let mut fds: Vec<libc::proc_fdinfo> = (0..count).map(|_| zeroed()).collect();
        let n = libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast(),
            (count * size_of::<libc::proc_fdinfo>()) as i32,
        );
        if n <= 0 {
            return vec![];
        }
        fds.iter()
            .take(n as usize / size_of::<libc::proc_fdinfo>())
            .filter_map(|fd| vnode_path_matching(pid, fd, &mut pred))
            .collect()
    }
}

fn sysctl_procargs(pid: i32, buf: &mut Vec<u8>) -> Option<usize> {
    const USUAL: usize = 64 * 1024;
    const ARG_MAX: usize = 1024 * 1024;
    for capacity in [USUAL, ARG_MAX] {
        if buf.len() < capacity {
            buf.resize(capacity, 0);
        }
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size = capacity;
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 || size < 4 || size > capacity {
            return None;
        }
        if size < capacity {
            return Some(size);
        }
    }
    None
}

/// argv of a process (KERN_PROCARGS2). Reuses a thread-local scratch buffer to avoid
/// per-call 64 KiB heap allocations on hot process-tree scans.
pub fn argv(pid: i32) -> Option<Vec<String>> {
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(vec![0u8; 64 * 1024]);
    }
    BUF.with(|cell| {
        let mut buf = cell.borrow_mut();
        let size = sysctl_procargs(pid, &mut buf)?;
        parse_procargs(&buf[..size])
    })
}

fn parse_procargs(block: &[u8]) -> Option<Vec<String>> {
    let argc = usize::try_from(i32::from_ne_bytes(block.get(..4)?.try_into().ok()?)).ok()?;
    let data = &block[4..];
    // skip exec path, then NUL padding
    let mut i = data.iter().position(|&b| b == 0)?;
    while i < data.len() && data[i] == 0 {
        i += 1;
    }
    // argc comes from the inspected process; never let it size an allocation.
    Some(
        data[i..]
            .split(|&b| b == 0)
            .take(argc)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect(),
    )
}

fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

type DetectCache = HashMap<(i32, u64), Agent>;

fn detect_cache() -> &'static Mutex<DetectCache> {
    static CACHE: OnceLock<Mutex<DetectCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn detect(pid: i32) -> Option<Agent> {
    let key = bsd_info(pid).map(|info| (pid, info.start_secs));
    if let Some(k) = key
        && let Some(&cached) = lock(detect_cache()).get(&k)
    {
        return Some(cached);
    }
    let exe = exe_path(pid).unwrap_or_default();
    let args = argv(pid).unwrap_or_default();
    let found = classify(&exe, &args);
    // Only cache positive agent detections: wrapper scripts (`exec node ...`) and JS
    // runtimes that mutate `process.title` keep the same (pid, start_secs).
    if let (Some(k), Some(agent)) = (key, found) {
        let mut cache = lock(detect_cache());
        if cache.len() >= 2048 {
            cache.clear();
        }
        cache.insert(k, agent);
    }
    found
}

fn is_pi(a0: &str, exe_b: &str, args: &[String]) -> bool {
    // Pi runs under a JS runtime: its process title is `pi`, or the script the
    // runtime was given lives in the package. A command line that merely mentions
    // the package (an editor on its README, grep) is not Pi.
    let runtime = |name: &str| matches!(name, "node" | "bun" | "deno");
    let script = args.iter().skip(1).find(|a| !a.starts_with('-'));
    a0 == "pi"
        || ((runtime(a0) || runtime(exe_b))
            && script.is_some_and(|s| s.contains("pi-coding-agent") || basename(s) == "pi"))
}

pub fn classify(exe: &str, args: &[String]) -> Option<Agent> {
    let a0 = args
        .first()
        .map(|s| basename(s.split(' ').next().unwrap_or(s)))
        .unwrap_or("");
    let sub = args.get(1).map(String::as_str).unwrap_or("");
    let exe_b = basename(exe);
    if a0 == "claude" || exe.contains("/claude/versions/") {
        if matches!(sub, "daemon" | "bg-pty-host" | "bg-spare" | "mcp" | "doctor" | "update")
            || args.iter().any(|a| a == "--bg-spare")
        {
            return None;
        }
        return Some(Agent::Claude);
    }
    if a0 == "codex" || exe_b == "codex" {
        return (!matches!(sub, "app-server" | "mcp-server" | "mcp" | "login" | "logout")).then_some(Agent::Codex);
    }
    if a0 == "agy" || exe_b == "agy" {
        return Some(Agent::Agy);
    }
    is_pi(a0, exe_b, args).then_some(Agent::Pi)
}

/// Breadth-first search below `root` (inclusive) for the first agent process.
pub fn find_agent(root: i32, max_depth: usize) -> Option<(i32, Agent)> {
    let mut level = vec![root];
    for depth in 0..=max_depth {
        for &pid in &level {
            if let Some(a) = detect(pid) {
                return Some((pid, a));
            }
        }
        if depth == max_depth {
            break;
        }
        level = level.iter().flat_map(|&p| children(p)).collect();
        if level.is_empty() {
            break;
        }
    }
    None
}

/// True for the shared Codex app-server daemon, which runs hooks for every Codex TUI.
pub fn is_codex_server(pid: i32) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<i32, u64>>> = OnceLock::new();
    let started = bsd_info(pid).map(|i| i.start_secs);
    if let Some(started) = started {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        if lock(cache).get(&pid) == Some(&started) {
            return true;
        }
    }
    let ok = argv(pid).is_some_and(|a| {
        a.first().is_some_and(|a0| basename(a0) == "codex") && a.iter().skip(1).any(|x| x == "app-server")
    });
    if ok && let Some(started) = started {
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut map = lock(cache);
        if map.len() >= 32 {
            map.clear();
        }
        map.insert(pid, started);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn classify_agents() {
        let pi_cli = "/x/node_modules/@earendil-works/pi-coding-agent/dist/cli.js";
        let cases: &[(&str, &[&str], Option<Agent>)] = &[
            ("/x/claude/versions/2.1.3", &["claude"], Some(Agent::Claude)),
            ("/x/claude/versions/2.1.3", &["claude", "bg-spare"], None),
            ("/opt/homebrew/bin/codex", &["codex", "--yolo"], Some(Agent::Codex)),
            ("/x/codex", &["/x/codex", "app-server"], None),
            ("/usr/bin/node", &["pi"], Some(Agent::Pi)),
            ("/usr/bin/node", &["node", "--no-warnings", pi_cli], Some(Agent::Pi)),
            (
                "/usr/bin/node",
                &[
                    "node",
                    "/Users/alice/.pi/agent/install/releases/1.0/node_modules/.bin/pi",
                ],
                Some(Agent::Pi),
            ),
            ("/usr/bin/vim", &["vim", "/src/pi-coding-agent/README.md"], None),
            ("/usr/bin/grep", &["grep", "-r", "pi-coding-agent", "."], None),
            ("/usr/bin/node", &["node", "build.js", "--out", "pi-coding-agent"], None),
            ("/Users/alice/.local/bin/agy", &["agy"], Some(Agent::Agy)),
            ("/bin/zsh", &["-zsh"], None),
        ];
        for (exe, args, expected) in cases {
            assert_eq!(classify(exe, &v(args)), *expected, "{exe} {args:?}");
        }
    }
    #[test]
    fn procargs_blocks_parse_argv_only() {
        let mut block = 2i32.to_ne_bytes().to_vec();
        block.extend_from_slice(b"/bin/codex\0\0\0\0codex\0--yolo\0HOME=/x\0");
        assert_eq!(parse_procargs(&block), Some(v(&["codex", "--yolo"])));
        assert_eq!(
            parse_procargs(&(-1i32).to_ne_bytes()),
            None,
            "a hostile argc must not size an allocation"
        );
        assert_eq!(parse_procargs(&[1, 0]), None);
        let mut unterminated = 1i32.to_ne_bytes().to_vec();
        unterminated.extend_from_slice(b"/bin/codex");
        assert_eq!(parse_procargs(&unterminated), None);
    }
    #[test]
    fn argv_survives_arguments_larger_than_the_usual_buffer() {
        // The shell stays alive (two commands), so its argv is the one inspected.
        let long = "x".repeat(100_000);
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 5; :", "overlord-test", &long])
            .spawn()
            .unwrap();
        let mut args = None;
        for _ in 0..20 {
            args = argv(child.id() as i32);
            if args.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = child.kill();
        let _ = child.wait();
        let args = args.expect("argv of a live child");
        assert_eq!(args.len(), 5);
        assert_eq!(&args[1..4], &v(&["-c", "sleep 5; :", "overlord-test"])[..]);
        assert_eq!(args[4].len(), long.len());
    }
}
