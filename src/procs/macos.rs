//! macOS process inspection via libproc/sysctl.

use std::ffi::CStr;
use std::mem::{size_of, zeroed};
use std::os::raw::{c_int, c_void};
use std::sync::Mutex;

use super::Output;
use crate::fs_util::lock;

fn info(pid: i32) -> Option<libc::proc_bsdinfo> {
    unsafe {
        let mut info: libc::proc_bsdinfo = zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as c_int;
        let n = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut c_void, size);
        (n == size).then_some(info)
    }
}

pub fn start_secs(pid: i32) -> Option<u64> {
    info(pid).map(|i| i.pbi_start_tvsec)
}

pub fn parent(pid: i32) -> Option<i32> {
    info(pid).and_then(|i| i32::try_from(i.pbi_ppid).ok())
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

fn open_fds(pid: i32) -> Vec<libc::proc_fdinfo> {
    let unit = size_of::<libc::proc_fdinfo>();
    unsafe {
        let bytes = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0);
        if bytes <= 0 {
            return vec![];
        }
        let count = (bytes as usize / unit + 32).min(16384);
        let mut fds: Vec<libc::proc_fdinfo> = (0..count).map(|_| zeroed()).collect();
        let size = (count * unit) as i32;
        let n = libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), size);
        fds.truncate(usize::try_from(n).unwrap_or(0) / unit);
        fds
    }
}

/// Open regular-file paths matching `pred` via libproc; filters before allocating `PathBuf`.
pub fn open_files_matching(pid: i32, mut pred: impl FnMut(&std::path::Path) -> bool) -> Vec<std::path::PathBuf> {
    let fds = open_fds(pid);
    fds.iter()
        .filter_map(|fd| unsafe { vnode_path_matching(pid, fd, &mut pred) })
        .collect()
}

/// Where the standard output goes; nothing if that cannot be told.
pub fn writes_to(pid: i32) -> Option<Output> {
    let fd = open_fds(pid).into_iter().find(|fd| fd.proc_fd == libc::STDOUT_FILENO)?;
    if fd.proc_fdtype != libc::PROX_FDTYPE_VNODE as u32 {
        return Some(Output::Nameless);
    }
    // SAFETY: `fd` is one of this process, as the kernel listed it.
    unsafe { vnode_path_matching(pid, &fd, &mut |_| true) }.map(Output::Path)
}

/// Whether it has such a file open beside its standard input and outputs.
pub fn opened_besides(pid: i32, mut pred: impl FnMut(&std::path::Path) -> bool) -> bool {
    open_fds(pid)
        .iter()
        .filter(|fd| fd.proc_fd > libc::STDERR_FILENO)
        // SAFETY: each is one of this process, as the kernel listed it.
        .any(|fd| unsafe { vnode_path_matching(pid, fd, &mut pred) }.is_some())
}

// sys/proc_info.h: socket_fdinfo, of which only these fields are read. Not in the libc crate.
#[repr(C)]
struct TcpSocket {
    before_kind: [u64; 32],
    kind: i32,
    reserved: u32,
    foreign_port: i32,
    /// In network order, as is the address.
    local_port: i32,
    before_address: [u32; 13],
    local_v4: [u8; 4],
    before_state: [u32; 4],
    state: i32,
    rest: [u32; 111],
}

const SOCKET_INFO: c_int = 3;
const TCP: i32 = 2;
const LISTENING: i32 = 1;

fn tcp_socket(pid: i32, fd: i32) -> Option<TcpSocket> {
    let size = size_of::<TcpSocket>() as c_int;
    // SAFETY: every bit pattern is a `TcpSocket`, and the kernel is told its size.
    unsafe {
        let mut info: TcpSocket = zeroed();
        let n = libc::proc_pidfdinfo(pid, fd, SOCKET_INFO, (&mut info as *mut TcpSocket).cast(), size);
        (n == size && info.kind == TCP).then_some(info)
    }
}

/// Whether the process listens on this port of 127.0.0.1.
pub fn listens_on(pid: i32, port: u16) -> bool {
    let is_it =
        |s: TcpSocket| s.state == LISTENING && s.local_port == i32::from(port.to_be()) && s.local_v4 == [127, 0, 0, 1];
    let fds = open_fds(pid);
    fds.iter()
        .filter(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
        .filter_map(|fd| tcp_socket(pid, fd.proc_fd))
        .any(is_it)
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

/// argv of a process (KERN_PROCARGS2). Reuses one scratch buffer to avoid per-call 64 KiB
/// heap allocations on hot process-tree scans, and one for each of the many threads.
pub fn argv(pid: i32) -> Option<Vec<String>> {
    static BUF: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let mut buf = lock(&BUF);
    let size = sysctl_procargs(pid, &mut buf)?;
    parse_procargs(&buf[..size])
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

#[cfg(test)]
mod tests {
    use super::*;
    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn a_socket_is_laid_out_as_the_kernel_writes_it() {
        use std::mem::offset_of;
        let fields = [
            offset_of!(TcpSocket, kind),
            offset_of!(TcpSocket, local_port),
            offset_of!(TcpSocket, local_v4),
            offset_of!(TcpSocket, state),
            size_of::<TcpSocket>(),
        ];
        assert_eq!(fields, [256, 268, 324, 344, 792]);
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
}
