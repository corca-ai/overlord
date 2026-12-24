//! Images pasted in a dashboard (`/api/image`), kept as files an agent on this host can open.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use tiny_http::Request;

use super::http_util::{Resp, err, json_resp, mutation_body};

/// A full-size phone photo that the clipboard turned into a PNG still fits.
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
/// How long a pasted image stays, for an agent that opens it late or once more.
const KEEP: Duration = Duration::from_secs(3 * 24 * 3600);
const PREFIX: &str = "paste-";

/// A short path without spaces: it is typed into the terminal for everyone to read.
#[cfg(not(test))]
fn folder() -> PathBuf {
    // SAFETY: `getuid` has no preconditions and cannot fail.
    PathBuf::from(format!("/tmp/overlord-{}", unsafe { libc::getuid() }))
}

#[cfg(test)]
fn folder() -> PathBuf {
    crate::test_dir::path().join("images")
}

/// What the bytes themselves say they are, whatever the sender calls them.
fn extension(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

/// Everyone on the machine may write to `/tmp`, so a folder already there is used only
/// if it is a real one, this user's, and closed to others.
fn private_folder(dir: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let found = std::fs::symlink_metadata(dir)?;
    // SAFETY: `getuid` has no preconditions and cannot fail.
    let own = found.uid() == unsafe { libc::getuid() };
    if found.is_dir() && own && found.mode() & 0o077 == 0 {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "{} is not a private folder of this user",
        dir.display()
    )))
}

fn remove_old(dir: &Path, keep: Duration) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > keep));
        if old && entry.file_name().to_string_lossy().starts_with(PREFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn save(dir: &Path, bytes: &[u8], extension: &str) -> io::Result<PathBuf> {
    private_folder(dir)?;
    remove_old(dir, KEEP);
    let mut stamp = crate::now_ms();
    loop {
        let path = dir.join(format!("{PREFIX}{stamp}.{extension}"));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            // Another image of the same millisecond.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => stamp += 1,
            Err(e) => return Err(e),
        }
    }
}

pub(super) fn api_image(req: &mut Request) -> Resp {
    let bytes = match mutation_body(req, MAX_IMAGE_BYTES) {
        Ok(bytes) => bytes,
        Err(resp) => return resp,
    };
    let Some(extension) = extension(&bytes) else {
        return err(415, "not a PNG, JPEG, GIF, or WebP image");
    };
    match save(&folder(), &bytes, extension) {
        Ok(path) => json_resp(200, &json!({ "path": path })),
        Err(e) => err(500, &format!("could not keep the image: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn the_bytes_name_the_format() {
        assert_eq!(extension(b"\x89PNG\r\n\x1a\n...."), Some("png"));
        assert_eq!(extension(b"\xff\xd8\xff\xe0"), Some("jpg"));
        assert_eq!(extension(b"RIFF\x01\x02\x03\x04WEBPVP8 "), Some("webp"));
        for other in [&b""[..], b"\x89PNG", b"<svg/>", b"RIFF\x01\x02\x03\x04WAVE"] {
            assert_eq!(extension(other), None);
        }
    }

    #[test]
    fn images_are_private_and_never_overwrite_each_other() {
        let dir = folder();
        let paths: Vec<_> = (0..5).map(|n| save(&dir, &[n], "png").unwrap()).collect();
        for (n, path) in paths.iter().enumerate() {
            assert_eq!(std::fs::read(path).unwrap(), [n as u8]);
            assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        }
        assert_eq!(dir.metadata().unwrap().mode() & 0o777, 0o700);
    }

    #[test]
    fn a_folder_someone_else_could_have_laid_out_is_refused() {
        let base = crate::test_dir::path();
        let (open, link) = (base.join("open"), base.join("link"));
        std::fs::create_dir(&open).unwrap();
        symlink(&open, &link).unwrap();
        std::fs::set_permissions(&open, PermissionsExt::from_mode(0o777)).unwrap();
        assert!(save(&open, b"x", "png").is_err());
        std::fs::set_permissions(&open, PermissionsExt::from_mode(0o700)).unwrap();
        assert!(save(&link, b"x", "png").is_err());
        assert!(save(&open, b"x", "png").is_ok());
    }

    #[test]
    fn only_old_images_are_cleared_away() {
        let dir = folder();
        let image = save(&dir, b"x", "png").unwrap();
        let other = dir.join("notes.txt");
        std::fs::write(&other, "x").unwrap();
        remove_old(&dir, KEEP);
        assert!(image.exists());
        std::thread::sleep(Duration::from_millis(5));
        remove_old(&dir, Duration::ZERO);
        assert!(!image.exists() && other.exists());
    }
}
