//! Replacing a file as a whole, so that a full disk or a crash cannot cost its old content
//! and nobody reads it half written.
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The new content, written beside the file it is to replace. Dropped without `commit`,
/// it leaves nothing behind.
pub(crate) struct Replacement<'a> {
    copy: PathBuf,
    target: &'a Path,
}

impl<'a> Replacement<'a> {
    /// `None` when another file in the place of `target` would not be the same to its owner
    /// (it has other names, an owner or attributes that cannot be kept), or cannot be made
    /// there: such a file has to be written in place.
    pub fn prepare(target: &'a Path, bytes: &[u8]) -> io::Result<Option<Self>> {
        let old = File::open(target)?;
        // To take its place needs a right to the folder only. One closed to changes stays as it is.
        drop(OpenOptions::new().write(true).open(target)?);
        let meta = old.metadata()?;
        if meta.nlink() > 1 {
            return Ok(None);
        }
        let copy = copy_name(target);
        let mut file = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&copy) {
            Ok(file) => file,
            // The folder is closed to new files, though the file itself may be open to changes.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Ok(None),
            Err(e) => return Err(e),
        };
        let replacement = Self { copy, target };
        file.write_all(bytes)?;
        match take_after(&file, &old, &meta) {
            // Writing in place on a full disk is what loses a file.
            Err(e) if matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => return Err(e),
            Err(_) => return Ok(None),
            Ok(()) => {}
        }
        file.sync_all()?;
        Ok(Some(replacement))
    }

    pub fn commit(self) -> io::Result<()> {
        std::fs::rename(&self.copy, self.target)
    }
}

impl Drop for Replacement<'_> {
    fn drop(&mut self) {
        // After `commit` there is none.
        let _ = std::fs::remove_file(&self.copy);
    }
}

fn copy_name(target: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    target.with_file_name(format!(".overlord-{}-{id}.tmp", std::process::id()))
}

fn take_after(new: &File, old: &File, meta: &Metadata) -> io::Result<()> {
    let made = new.metadata()?;
    if (made.uid(), made.gid()) != (meta.uid(), meta.gid()) {
        std::os::unix::fs::fchown(new, Some(meta.uid()), Some(meta.gid()))?;
    }
    copy_attributes(old, new)?;
    new.set_permissions(meta.permissions())
}

#[cfg(target_os = "macos")]
fn copy_attributes(old: &File, new: &File) -> io::Result<()> {
    let what = libc::COPYFILE_ACL | libc::COPYFILE_XATTR;
    match unsafe { libc::fcopyfile(old.as_raw_fd(), new.as_raw_fd(), std::ptr::null_mut(), what) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Refuses a file with attributes or an ACL, except for the label SELinux gives every file,
/// which a new file gets from its folder.
#[cfg(not(target_os = "macos"))]
fn copy_attributes(old: &File, _new: &File) -> io::Result<()> {
    let mut names = [0u8; 256];
    let size = unsafe { libc::flistxattr(old.as_raw_fd(), names.as_mut_ptr().cast(), names.len()) };
    let Ok(size) = usize::try_from(size) else {
        let error = io::Error::last_os_error();
        let without = error.raw_os_error() == Some(libc::ENOTSUP);
        return if without { Ok(()) } else { Err(error) };
    };
    let mut kept = names[..size].split(|b| *b == 0).filter(|name| !name.is_empty());
    if kept.all(|name| name == b"security.selinux") {
        return Ok(());
    }
    Err(io::Error::other("extended attributes"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn file(name: &str) -> PathBuf {
        let dir = crate::state_file("replaced");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), "old").unwrap();
        dir.join(name)
    }

    fn beside(path: &Path) -> usize {
        std::fs::read_dir(path.parent().unwrap()).unwrap().count()
    }

    #[test]
    fn the_old_content_stays_until_the_new_one_takes_its_place() {
        let path = file("run.sh");
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o754)).unwrap();
        let abandoned = Replacement::prepare(&path, b"new").unwrap().unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), beside(&path)), (b"old".to_vec(), 2));
        drop(abandoned);
        assert_eq!(beside(&path), 1);
        Replacement::prepare(&path, b"new").unwrap().unwrap().commit().unwrap();
        assert_eq!((std::fs::read(&path).unwrap(), beside(&path)), (b"new".to_vec(), 1));
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777, 0o754);
    }

    #[test]
    fn a_file_closed_to_changes_stays_as_it_is() {
        let path = file("closed.md");
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o444)).unwrap();
        let refused = Replacement::prepare(&path, b"new").map(|made| made.is_some());
        assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(beside(&path), 1);
    }

    #[test]
    fn a_file_that_cannot_be_replaced_alike_is_left_to_be_written_in_place() {
        let linked = file("a.md");
        std::fs::hard_link(&linked, linked.with_file_name("b.md")).unwrap();
        assert!(Replacement::prepare(&linked, b"new").unwrap().is_none());
        assert_eq!(beside(&linked), 2);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn attributes_are_kept() {
        let path = file("tagged.md");
        let xattr = |args: &[&str]| {
            let out = std::process::Command::new("/usr/bin/xattr")
                .args(args)
                .arg(&path)
                .output();
            String::from_utf8(out.unwrap().stdout).unwrap()
        };
        let set = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", "example.tag", "blue"])
            .arg(&path)
            .status();
        assert!(set.unwrap().success());
        Replacement::prepare(&path, b"new").unwrap().unwrap().commit().unwrap();
        assert_eq!(xattr(&["-p", "example.tag"]).trim(), "blue");
    }
}
