//! File listing confined to a configured root, with descriptor-relative traversal.
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Component, Path, PathBuf};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".next",
    ".nuxt",
    ".venv",
    "venv",
    "__pycache__",
    ".cache",
    ".turbo",
    "build",
];
const MAX_VISITS: usize = 4000;
const MAX_RESULTS: usize = 80;

fn clean_dir(dir: &str) -> Result<PathBuf, String> {
    let mut path = PathBuf::new();
    for component in Path::new(dir).components() {
        match component {
            Component::Normal(p) if p != ".git" => path.push(p),
            Component::CurDir => {}
            _ => return Err("invalid directory".into()),
        }
    }
    Ok(path)
}

fn entry_json(root: &Path, rel: &Path, is_dir: bool) -> Value {
    let path = root.join(rel);
    json!({"name": path.file_name().unwrap_or_default().to_string_lossy(), "rel": rel.to_string_lossy(),
        "path": path.to_string_lossy(), "is_dir": is_dir,
        "previewable": !is_dir && crate::files::kind(&path).is_some()})
}

/// The fd path identifies an open directory; entry names are inspected without following links.
fn entries(dir: &File) -> Result<Vec<(std::ffi::OsString, bool)>, String> {
    let fd_path = format!("/dev/fd/{}", dir.as_raw_fd());
    let mut result = Vec::new();
    for entry in std::fs::read_dir(fd_path).map_err(|e| e.to_string())?.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() || kind.is_file() {
            result.push((entry.file_name(), kind.is_dir()));
        }
    }
    Ok(result)
}

fn first_directory(clean: &Path, query: &str) -> PathBuf {
    if query.is_empty() {
        clean.to_path_buf()
    } else {
        PathBuf::new()
    }
}

fn collect(root: &Path, handle: &File, clean: &Path, query: &str) -> Result<Vec<Value>, String> {
    let mut queue = VecDeque::from([first_directory(clean, query)]);
    let mut found = Vec::new();
    let mut visited = 0;
    while let Some(rel) = queue.pop_front() {
        let target =
            crate::rooted::relative(handle, &rel, libc::O_RDONLY | libc::O_DIRECTORY).map_err(|e| e.to_string())?;
        for (name, is_dir) in entries(&target)? {
            visited += 1;
            if !query.is_empty() && (visited > MAX_VISITS || found.len() >= MAX_RESULTS) {
                break;
            }
            let child = rel.join(&name);
            let name_text = name.to_string_lossy();
            if name_text == ".git" {
                continue;
            }
            if query.is_empty() || (!is_dir && child.to_string_lossy().to_ascii_lowercase().contains(query)) {
                found.push(entry_json(root, &child, is_dir));
            }
            if !query.is_empty() && is_dir && !SKIP_DIRS.contains(&name_text.as_ref()) {
                queue.push_back(child);
            }
        }
        if query.is_empty() || visited > MAX_VISITS || found.len() >= MAX_RESULTS {
            break;
        }
    }
    Ok(found)
}

pub fn list_files(cwd: &Path, dir: &str, query: &str) -> Result<Value, String> {
    let (root, handle) = crate::rooted::configured(cwd, libc::O_RDONLY | libc::O_DIRECTORY)
        .map_err(|_| "project directory is outside configured file roots".to_string())?;
    let clean = clean_dir(dir)?;
    let query = query.trim().to_ascii_lowercase();
    let mut found = collect(&root, &handle, &clean, &query)?;
    found.sort_by_key(|v| {
        (
            !v["is_dir"].as_bool().unwrap_or(false),
            v["name"].as_str().unwrap_or("").to_ascii_lowercase(),
        )
    });
    Ok(
        json!({"root": root.to_string_lossy(), "dir": if query.is_empty() { clean.to_string_lossy().into_owned() } else { String::new() }, "entries": found}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn listing_and_search_refuse_symlink_replacements() {
        let tmp = std::env::temp_dir().join(format!("overlord-project-rooted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("root/docs")).unwrap();
        std::fs::create_dir_all(tmp.join("outside")).unwrap();
        std::fs::write(tmp.join("root/docs/inside.txt"), b"inside").unwrap();
        std::fs::write(tmp.join("outside/secret.txt"), b"secret").unwrap();
        let root = tmp.join("root");
        let handle = crate::rooted::open(&root, Path::new(""), libc::O_RDONLY | libc::O_DIRECTORY).unwrap();
        std::fs::rename(root.join("docs"), root.join("moved")).unwrap();
        symlink(tmp.join("outside"), root.join("docs")).unwrap();
        assert!(collect(&root, &handle, Path::new("docs"), "").is_err());
        let results = collect(&root, &handle, Path::new(""), "secret").unwrap();
        assert!(results.is_empty());
        let results = collect(&root, &handle, Path::new(""), "").unwrap();
        assert!(!results.iter().any(|v| v["name"] == "docs"));
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
