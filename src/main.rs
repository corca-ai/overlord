mod agy;
mod codex_server;
mod daemon;
mod ext;
mod file_replace;
mod file_state;
mod files;
mod fs_util;
mod gzip;
mod hook;
mod install;
mod live;
mod lookers;
mod memory;
mod metrics;
mod pointer;
mod procs;
mod project;
mod push;
mod push_crypto;
mod push_http;
mod push_presence;
mod push_transition;
mod questions;
mod quota;
mod quota_collect;
mod quota_statusline;
mod settings;
mod team;
#[cfg(test)]
mod test_dir;
mod tmux;
mod viewport;

use std::path::PathBuf;

#[global_allocator]
static ALLOCATOR: memory::Returning = memory::Returning;

/// A file in overlord's state directory (`~/.overlord`). `OVERLORD_SOCK` names the
/// retired hook socket; its directory still relocates all state.
#[cfg(not(test))]
pub fn state_file(name: &str) -> PathBuf {
    let socket = match std::env::var("OVERLORD_SOCK").ok().filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(".overlord/hook.sock"),
    };
    socket.with_file_name(name)
}

/// Every unit test keeps its state in a folder of its own.
#[cfg(test)]
pub fn state_file(name: &str) -> PathBuf {
    test_dir::path().join(name)
}

/// Wall-clock Unix time in milliseconds (0 if the clock predates the epoch).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn short_hostname() -> String {
    let mut buf = [0u8; 256];
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if rc != 0 {
        return "unknown".into();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let s = String::from_utf8_lossy(&buf[..end]).into_owned();
    s.split('.').next().unwrap_or(&s).to_string()
}

const USAGE: &str = "\
Overlord shows the coding agents in tmux on all your machines in one web page, and lets them work together.

Agents working together
  overlord collab                                 how to: agents read this first
  overlord list                                   machines, their load, agents and account usage
  overlord send NAME@HOST 'message'               leave an agent a message
  overlord wait [--timeout 30m]                   read messages, or wait for one

Managing Overlord
  overlord daemon [--listen 127.0.0.1:7377] [--name NAME] [--peer NAME=URL]...
  overlord ext <list|check|add|remove|enable|disable> [arg]
  overlord install-pi-link [--uninstall]
  overlord install-quota-statusline [--uninstall]
  overlord quota-statusline                       Claude Code statusLine wrapper
  overlord scan                                   print detected sessions
  overlord hook ...                               no-op kept for hooks cached by running CLIs
  overlord install-hooks --uninstall [claude] [codex]   remove hooks installed by old versions
  overlord version";

fn parse_daemon_config(rest: &[String]) -> daemon::Config {
    let mut cfg = daemon::Config {
        listen: "127.0.0.1:7377".into(),
        name: short_hostname(),
        peers: Vec::new(),
        one_way: daemon::one_way_hosts(),
    };
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let val = it.next().cloned();
        match (a.as_str(), val) {
            ("--listen", Some(v)) => cfg.listen = v,
            ("--name", Some(v)) => cfg.name = v,
            ("--peer", Some(v)) => match v.split_once('=') {
                Some((n, u)) if !n.is_empty() && !u.trim_end_matches('/').is_empty() => {
                    cfg.peers.push((n.into(), u.trim_end_matches('/').into()));
                }
                _ => die("--peer expects NAME=URL"),
            },
            _ => die(USAGE),
        }
    }
    cfg
}

fn or_die(res: Result<(), String>) {
    if let Err(e) = res {
        die(&e);
    }
}

/// Whoever reads our words may have had enough, as `head` does. Rust would panic at that; other
/// commands just end. The daemon and the status line write to programs of their own, and must
/// outlive them.
fn end_with_the_reader() {
    // SAFETY: the default action is a valid handler, and no other thread runs yet.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]).to_vec();
    let uninstall = rest.iter().any(|a| a == "--uninstall");
    let command = args.first().map(String::as_str);
    if !matches!(command, Some("daemon" | "hook" | "quota-statusline")) {
        end_with_the_reader();
    }
    match command {
        Some("hook") => hook::run(&rest),
        Some("daemon") => daemon::run(parse_daemon_config(&rest)),
        Some("ext") => or_die(ext::cli::run(&rest)),
        Some("install-hooks") => or_die(install::run(&rest)),
        Some("install-pi-link") => or_die(install::pi_link(uninstall)),
        Some("install-quota-statusline") => or_die(quota_statusline::run_install(uninstall)),
        Some("quota-statusline") => quota_statusline::run_statusline(),
        Some("scan") => daemon::print_scan(),
        Some("list") if rest.is_empty() => std::process::exit(team::cli::list()),
        Some("send") => std::process::exit(team::cli::send(&rest)),
        Some("wait") => std::process::exit(team::cli::wait(&rest)),
        Some("version" | "--version" | "-V") => println!("overlord {}", env!("CARGO_PKG_VERSION")),
        Some("collab") => team::cli::collab(),
        None | Some("help" | "--help" | "-h") => println!("{USAGE}"),
        _ => die(USAGE),
    }
}

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2);
}
