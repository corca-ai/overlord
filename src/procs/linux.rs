//! Linux process inspection via `/proc`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::Output;

fn proc_file(pid: i32, name: &str) -> PathBuf {
    PathBuf::from(format!("/proc/{pid}/{name}"))
}

/// Fields of `/proc/<pid>/stat` after the command name, which may itself contain
/// spaces and parentheses: index 0 is the state, 1 the parent pid, 19 the start time.
fn stat_fields(stat: &str) -> impl Iterator<Item = &str> {
    stat.rsplit_once(')')
        .map_or("", |(_, rest)| rest)
        .split_ascii_whitespace()
}

fn boot_secs() -> Option<u64> {
    // Read once: the kernel derives btime from the wall clock, so it moves when the clock is stepped.
    static BOOT: OnceLock<Option<u64>> = OnceLock::new();
    *BOOT.get_or_init(|| {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        stat.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()
    })
}

pub fn start_secs(pid: i32) -> Option<u64> {
    let stat = std::fs::read_to_string(proc_file(pid, "stat")).ok()?;
    let ticks: u64 = stat_fields(&stat).nth(19)?.parse().ok()?;
    let per_sec = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    Some(boot_secs()? + ticks.checked_div(per_sec)?)
}

pub fn parent(pid: i32) -> Option<i32> {
    let stat = std::fs::read_to_string(proc_file(pid, "stat")).ok()?;
    stat_fields(&stat).nth(1)?.parse().ok()
}

/// Children by scanning every process's parent pid, for kernels without `CONFIG_PROC_CHILDREN`.
fn children_by_ppid(pid: i32) -> Vec<i32> {
    let parent = pid.to_string();
    let child = |entry: std::fs::DirEntry| {
        let candidate: i32 = entry.file_name().to_str()?.parse().ok()?;
        let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
        (stat_fields(&stat).nth(1) == Some(parent.as_str())).then_some(candidate)
    };
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(child)
        .collect()
}

pub fn children(pid: i32) -> Vec<i32> {
    // The kernel lists children under the thread that forked them.
    let Ok(tasks) = std::fs::read_dir(proc_file(pid, "task")) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for task in tasks.flatten() {
        match std::fs::read_to_string(task.path().join("children")) {
            Ok(list) => found.extend(list.split_ascii_whitespace().filter_map(|p| p.parse::<i32>().ok())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && task.path().exists() => {
                return children_by_ppid(pid);
            }
            Err(_) => {}
        }
    }
    found
}

/// Target of a `/proc` symlink to a file. An unlinked target (a binary replaced by
/// an upgrade while it runs) is reported under the path it had.
fn link_path(link: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(link).ok()?;
    let text = target.to_str()?;
    text.starts_with('/')
        .then(|| PathBuf::from(text.strip_suffix(" (deleted)").unwrap_or(text)))
}

pub fn exe_path(pid: i32) -> Option<String> {
    link_path(&proc_file(pid, "exe")).map(|p| p.to_string_lossy().into_owned())
}

pub fn cwd(pid: i32) -> Option<String> {
    link_path(&proc_file(pid, "cwd")).map(|p| p.to_string_lossy().into_owned())
}

/// Open file paths matching `pred`; sockets, pipes and anonymous inodes have no path.
pub fn open_files_matching(pid: i32, mut pred: impl FnMut(&Path) -> bool) -> Vec<PathBuf> {
    std::fs::read_dir(proc_file(pid, "fd"))
        .into_iter()
        .flatten()
        .flatten()
        .take(16384)
        .filter_map(|fd| link_path(&fd.path()))
        .filter(|path| pred(path))
        .collect()
}

/// Where the standard output goes; nothing if that cannot be told.
pub fn writes_to(pid: i32) -> Option<Output> {
    let link = std::fs::read_link(proc_file(pid, "fd/1")).ok()?;
    // Others read `pipe:[123]`.
    Some(if link.is_absolute() {
        Output::Path(link)
    } else {
        Output::Nameless
    })
}

/// Whether it has such a file open beside its standard input and outputs.
pub fn opened_besides(pid: i32, pred: impl Fn(&Path) -> bool) -> bool {
    let besides = |name: &std::ffi::OsStr| name.to_str().and_then(|n| n.parse().ok()).is_some_and(|fd: i32| fd > 2);
    std::fs::read_dir(proc_file(pid, "fd"))
        .into_iter()
        .flatten()
        .flatten()
        .take(16384)
        .filter(|fd| besides(&fd.file_name()))
        .filter_map(|fd| link_path(&fd.path()))
        .any(|path| pred(&path))
}

/// Inodes of the sockets that listen on this port of 127.0.0.1.
fn listeners(table: &str, port: u16) -> Vec<String> {
    let address = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
    let inode = |line: &str| {
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        let listens = fields.len() > 9 && fields[1] == address && fields[3] == "0A";
        listens.then(|| format!("socket:[{}]", fields[9]))
    };
    table.lines().filter_map(inode).collect()
}

/// Whether the process listens on this port of 127.0.0.1.
pub fn listens_on(pid: i32, port: u16) -> bool {
    let table = std::fs::read_to_string(proc_file(pid, "net/tcp")).unwrap_or_default();
    let sockets = listeners(&table, port);
    let is_one = |link: PathBuf| link.to_str().is_some_and(|l| sockets.iter().any(|s| s == l));
    !sockets.is_empty()
        && std::fs::read_dir(proc_file(pid, "fd"))
            .into_iter()
            .flatten()
            .flatten()
            .take(16384)
            .filter_map(|fd| std::fs::read_link(fd.path()).ok())
            .any(is_one)
}

/// argv of a process, bounded like the kernel bounds a command line.
pub fn argv(pid: i32) -> Option<Vec<String>> {
    const ARG_MAX: u64 = 2 * 1024 * 1024;
    let mut block = Vec::new();
    std::fs::File::open(proc_file(pid, "cmdline"))
        .ok()?
        .take(ARG_MAX)
        .read_to_end(&mut block)
        .ok()?;
    // Kernel threads and zombies have an empty command line.
    let block = block.strip_suffix(&[0]).unwrap_or(&block);
    (!block.is_empty()).then(|| {
        block
            .split(|&b| b == 0)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_fields_skip_a_hostile_command_name() {
        let stat = "42 (a) b (c) R 7 42 42 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 12345 0 0";
        let fields: Vec<_> = stat_fields(stat).collect();
        assert_eq!((fields[0], fields[1], fields[19]), ("R", "7", "12345"));
        assert_eq!(stat_fields("garbage").count(), 0);
    }

    #[test]
    fn own_process_is_described_by_proc() {
        let me = std::process::id() as i32;
        let now = crate::now_ms() / 1000;
        let born = start_secs(me).unwrap();
        assert!(born <= now + 1 && now - born < 3600, "{born} vs {now}");
        assert_eq!(start_secs(me), Some(born));
        assert_eq!(
            exe_path(me),
            std::env::current_exe().ok().map(|p| p.display().to_string())
        );
        assert_eq!(cwd(me), std::env::current_dir().ok().map(|p| p.display().to_string()));
        assert_eq!(start_secs(i32::MAX), None);
        assert!(children(i32::MAX).is_empty() && argv(i32::MAX).is_none());
    }

    #[test]
    fn children_are_found_by_both_methods() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 5; :"])
            .spawn()
            .unwrap();
        let (pid, me) = (child.id() as i32, std::process::id() as i32);
        let (listed, scanned) = (children(me), children_by_ppid(me));
        let _ = child.kill();
        let _ = child.wait();
        assert!(listed.contains(&pid), "{listed:?}");
        assert!(scanned.contains(&pid), "{scanned:?}");
    }

    #[test]
    fn unlinked_targets_keep_their_path_and_non_files_have_none() {
        let dir = std::env::temp_dir().join(format!("overlord-procs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("link");
        for (target, expected) in [
            ("/x/codex (deleted)", Some("/x/codex")),
            ("/x/codex", Some("/x/codex")),
            ("socket:[123]", None),
        ] {
            std::os::unix::fs::symlink(target, &link).unwrap();
            assert_eq!(link_path(&link), expected.map(PathBuf::from));
            std::fs::remove_file(&link).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
