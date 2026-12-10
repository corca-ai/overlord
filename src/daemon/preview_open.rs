//! Descriptor-relative no-follow opening for preview capability scopes.
use std::ffi::CString;
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

fn open_at(dir: &File, name: &std::ffi::OsStr, directory: bool) -> Option<File> {
    let name = CString::new(name.as_bytes()).ok()?;
    let mut flags = libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK;
    if directory {
        flags |= libc::O_DIRECTORY;
    }
    // SAFETY: dir owns a live descriptor and name is NUL-terminated; a successful openat
    // returns a fresh descriptor owned only by the resulting File.
    let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
    if fd < 0 {
        return None;
    }
    // SAFETY: fd was returned by openat above and has not been closed or wrapped.
    Some(unsafe { File::from_raw_fd(fd) })
}

/// Pin an absolute directory without following any component links.
pub(super) fn open_root(path: &Path) -> Option<File> {
    if !path.is_absolute() {
        return None;
    }
    let mut current = File::open("/").ok()?;
    for part in path.components() {
        match part {
            Component::RootDir => (),
            Component::Normal(name) => current = open_at(&current, name, true)?,
            _ => return None,
        }
    }
    Some(current)
}

/// Traverse from a pinned root; neither directories nor the final file may be links.
pub(super) fn open_file(root: &File, path: &Path) -> Option<File> {
    let parts: Vec<_> = path.components().collect();
    if parts.is_empty() || parts.iter().any(|part| !matches!(part, Component::Normal(_))) {
        return None;
    }
    let mut current = root.try_clone().ok()?;
    for (index, part) in parts.iter().enumerate() {
        let Component::Normal(name) = part else {
            return None;
        };
        current = open_at(&current, name, index + 1 < parts.len())?;
    }
    current.metadata().ok()?.is_file().then_some(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::symlink;

    #[test]
    fn rejects_replaced_leaf_and_directory_symlinks() {
        let base = std::env::temp_dir().join(format!("overlord-preview-open-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let base = std::fs::canonicalize(base).unwrap();
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(root.join("sub/file.txt"), b"safe").unwrap();
        std::fs::write(outside.join("file.txt"), b"secret").unwrap();
        let handle = open_root(&root).unwrap();
        let mut already_open = open_file(&handle, Path::new("sub/file.txt")).unwrap();
        std::fs::remove_file(root.join("sub/file.txt")).unwrap();
        symlink(outside.join("file.txt"), root.join("sub/file.txt")).unwrap();
        assert!(open_file(&handle, Path::new("sub/file.txt")).is_none());
        let mut held_content = String::new();
        already_open.read_to_string(&mut held_content).unwrap();
        assert_eq!(held_content, "safe");
        std::fs::remove_file(root.join("sub/file.txt")).unwrap();
        std::fs::remove_dir(root.join("sub")).unwrap();
        symlink(&outside, root.join("sub")).unwrap();
        assert!(open_file(&handle, Path::new("sub/file.txt")).is_none());
        assert!(open_file(&handle, Path::new("../outside/file.txt")).is_none());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn directory_replacement_does_not_redirect_a_pinned_root() {
        let base = std::env::temp_dir().join(format!("overlord-preview-root-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let base = std::fs::canonicalize(base).unwrap();
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(root.join("file.txt"), b"safe").unwrap();
        std::fs::write(outside.join("file.txt"), b"secret").unwrap();
        let handle = open_root(&root).unwrap();
        std::fs::rename(&root, base.join("moved")).unwrap();
        symlink(&outside, &root).unwrap();
        let mut content = String::new();
        open_file(&handle, Path::new("file.txt"))
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "safe");
        assert!(open_root(&root).is_none());
        let _ = std::fs::remove_dir_all(base);
    }
}
