//! Descriptor-relative traversal under an explicitly configured directory.
//!
//! Every path component is opened without following symbolic links. A retained
//! directory handle, rather than a checked pathname, anchors subsequent operations.
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

pub fn normalized(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::from("/");
    for c in path.components() {
        match c {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(p) => out.push(p),
            Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

fn open_component(dir: &File, part: &std::ffi::OsStr, flags: libc::c_int) -> io::Result<File> {
    let name = CString::new(part.as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: `dir` and `name` are valid throughout this call; on success the
    // returned descriptor is newly owned and immediately wrapped in `File`.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a newly opened owned descriptor.
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn walk(mut dir: File, path: &Path, last_flags: libc::c_int) -> io::Result<File> {
    let components: Vec<_> = path.components().collect();
    for (idx, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let flags = if idx + 1 == components.len() {
            last_flags
        } else {
            libc::O_RDONLY | libc::O_DIRECTORY
        };
        dir = open_component(&dir, part, flags)?;
    }
    Ok(dir)
}

pub fn relative(dir: &File, path: &Path, flags: libc::c_int) -> io::Result<File> {
    walk(dir.try_clone()?, path, flags)
}

pub fn configured(path: &Path, flags: libc::c_int) -> io::Result<(PathBuf, File)> {
    let path = normalized(path).ok_or(io::ErrorKind::InvalidInput)?;
    let roots = std::env::var_os("OVERLORD_FILE_ROOTS").unwrap_or_default();
    for root in std::env::split_paths(&roots) {
        let Some(root) = normalized(&root) else { continue };
        let Ok(rel) = path.strip_prefix(&root) else { continue };
        if let Ok(file) = open(&root, rel, flags) {
            return Ok((path, file));
        }
    }
    Err(io::ErrorKind::PermissionDenied.into())
}

/// Open a root by walking from `/`, then traverse `relative` from its descriptor.
pub fn open(root: &Path, relative: &Path, flags: libc::c_int) -> io::Result<File> {
    let absolute = normalized(root).ok_or(io::ErrorKind::InvalidInput)?;
    let slash = File::open("/")?;
    let root_dir = walk(
        slash,
        absolute.strip_prefix("/").map_err(|_| io::ErrorKind::InvalidInput)?,
        libc::O_RDONLY | libc::O_DIRECTORY,
    )?;
    walk(root_dir, relative, flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn refuses_symlink_components_and_parent_paths() {
        let tmp = std::env::temp_dir().join(format!("overlord-rooted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("root/inside")).unwrap();
        std::fs::write(tmp.join("root/inside/a"), b"ok").unwrap();
        symlink("inside", tmp.join("root/link")).unwrap();
        assert!(open(&tmp.join("root"), Path::new("inside/a"), libc::O_RDONLY).is_ok());
        assert!(open(&tmp.join("root"), Path::new("link/a"), libc::O_RDONLY).is_err());
        assert!(open(&tmp.join("root"), Path::new("../root/inside/a"), libc::O_RDONLY).is_err());
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
