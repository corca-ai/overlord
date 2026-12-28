//! Process inspection and agent classification. No subprocesses are spawned;
//! the per-OS primitives live in `procs/macos.rs` (libproc/sysctl) and `procs/linux.rs` (`/proc`).

#[cfg(target_os = "linux")]
#[path = "procs/linux.rs"]
mod sys;
#[cfg(target_os = "macos")]
#[path = "procs/macos.rs"]
mod sys;

use crate::fs_util::lock;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
pub use sys::{argv, children, cwd, exe_path, listens_on, open_files_matching, opened_besides, parent, writes_to};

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

/// Where the standard output of a process goes.
pub enum Output {
    Path(PathBuf),
    /// A pipe or a socket.
    Nameless,
}

pub struct BsdInfo {
    pub start_secs: u64,
}

pub fn bsd_info(pid: i32) -> Option<BsdInfo> {
    sys::start_secs(pid).map(|start_secs| BsdInfo { start_secs })
}

/// Whether there is such a process, be it one of another user.
pub fn exists(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 is sent to nobody; it only asks.
    let asked = unsafe { libc::kill(pid, 0) } == 0;
    asked || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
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

fn is_terminal(path: &Path) -> bool {
    let path = path.to_string_lossy();
    ["/dev/tty", "/dev/pts/", "/dev/console"]
        .iter()
        .any(|t| path.starts_with(t))
}

/// Whether what the process prints certainly goes elsewhere than to a terminal. Antigravity turns
/// its standard output to a log and draws on a terminal that it opened besides.
pub fn is_headless(pid: i32) -> bool {
    let elsewhere = match writes_to(pid) {
        Some(Output::Path(path)) => !is_terminal(&path),
        Some(Output::Nameless) => true,
        None => false,
    };
    elsewhere && !opened_besides(pid, is_terminal)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_process_is_headless_if_its_output_goes_to_a_file_or_a_pipe() {
        use std::process::{Command, Stdio};
        let headless = |script: &str, out: Stdio| {
            let mut shell = Command::new("/bin/sh");
            let mut child = shell
                .args(["-c", script])
                .stdout(out)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            // Until the script has turned its output.
            std::thread::sleep(std::time::Duration::from_millis(100));
            let found = is_headless(child.id() as i32);
            let _ = child.kill();
            let _ = child.wait();
            found
        };
        let waits = "read x; :";
        assert!(headless(waits, Stdio::null()) && headless(waits, Stdio::piped()));
        let (mut ours, mut theirs) = (0, 0);
        let null = std::ptr::null_mut();
        // SAFETY: both ends are written by the call and owned here from then on.
        let terminal = unsafe {
            assert_eq!(libc::openpty(&mut ours, &mut theirs, null, null.cast(), null.cast()), 0);
            use std::os::fd::FromRawFd;
            (std::fs::File::from_raw_fd(ours), std::fs::File::from_raw_fd(theirs))
        };
        let theirs = || terminal.1.try_clone().unwrap().into();
        assert!(!headless(waits, theirs()));
        assert!(!headless("exec 5>&1 >/dev/null; read x; :", theirs()), "it draws there");
        assert!(!is_headless(i32::MAX), "nobody knows");
    }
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
    fn a_listener_is_known_by_its_loopback_port() {
        let me = std::process::id() as i32;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(listens_on(me, port));
        assert!(!listens_on(1, port) && !listens_on(i32::MAX, port));
        let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        assert!(
            !listens_on(me, client.local_addr().unwrap().port()),
            "connected, not listening"
        );
        drop((listener, client));
        assert!(!listens_on(me, port));
        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        assert!(!listens_on(me, v6.local_addr().unwrap().port()), "another address");
    }
    #[test]
    fn argv_survives_arguments_larger_than_the_usual_buffer() {
        // The shell stays alive (two commands), so its argv is the one inspected.
        let long = "x".repeat(100_000);
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 5; :", "overlord-test", &long])
            .spawn()
            .unwrap();
        // Linux can still show the spawning process's command line for an instant after spawn.
        let args = (0..100).find_map(|_| {
            let args = argv(child.id() as i32).filter(|a| a.len() == 5);
            if args.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            args
        });
        let _ = child.kill();
        let _ = child.wait();
        let args = args.expect("argv of a live child");
        assert_eq!(&args[1..4], &v(&["-c", "sleep 5; :", "overlord-test"])[..]);
        assert_eq!(args[4].len(), long.len());
    }
}
