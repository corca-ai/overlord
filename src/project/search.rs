//! Finding a file by a part of its name or path. Git knows every file of a repository, also
//! of a very large one, and what is ignored there; elsewhere the folders are walked.
use super::{SKIP_DIRS, entry_json, run_git};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

const MAX_VISITS: usize = 20_000;
const MAX_RESULTS: usize = 80;

/// Paths relative to the folder that was searched, and whether that was all of it.
struct Found {
    paths: Vec<String>,
    complete: bool,
}

/// How well a path answers: its file's name as a whole, the start of it, a part of it, or
/// only the folders on the way. The shorter of two is likelier to be meant.
fn rank(rel: &str, needle: &str) -> Option<(u8, usize)> {
    let path = whole_syllables(rel.to_lowercase());
    let name = path.rsplit('/').next().unwrap_or(&path);
    let class = if name == needle {
        0
    } else if name.starts_with(needle) {
        1
    } else if name.contains(needle) {
        2
    } else if path.contains(needle) {
        3
    } else {
        return None;
    };
    Some((class, rel.len()))
}

/// Hangul as it is typed. Some programs on a Mac name a file with each syllable taken apart.
fn whole_syllables(text: String) -> String {
    const VOWELS: u32 = 21;
    const FINALS: u32 = 28;
    let index = |c: char, first: u32, count: u32| (c as u32).checked_sub(first).filter(|i| *i < count);
    if !text.chars().any(|c| index(c, 0x1100, 19).is_some()) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let last = out.chars().next_back();
        let open = last.and_then(|l| index(l, 0xac00, 19 * VOWELS * FINALS).filter(|i| i % FINALS == 0));
        let joined = match (last.and_then(|l| index(l, 0x1100, 19)), index(c, 0x1161, VOWELS)) {
            (Some(initial), Some(vowel)) => Some(0xac00 + (initial * VOWELS + vowel) * FINALS),
            _ => open
                .zip(index(c, 0x11a8, FINALS - 1))
                .map(|(open, end)| 0xac00 + open + end + 1),
        };
        if joined.is_some() {
            out.pop();
        }
        out.push(joined.and_then(char::from_u32).unwrap_or(c));
    }
    out
}

/// Repositories within one that are searched too.
const MAX_NESTED: usize = 50;

/// The submodules in the folder, which git lists by their names only.
fn submodules(dir: &Path) -> Vec<String> {
    let top = dir.ancestors().find(|above| above.join(".git").exists());
    if !top.is_some_and(|top| top.join(".gitmodules").exists()) {
        return Vec::new();
    }
    let listed = run_git(dir, &["ls-files", "-sz"]).map_or_else(String::new, |(_, out)| out);
    listed
        .split('\0')
        .filter(|entry| entry.starts_with("160000 "))
        .filter_map(|entry| Some(entry.split_once('\t')?.1.to_string()))
        .collect()
}

/// Adds what matches in the repository at `within`, a folder of `root`, and tells which others it holds.
fn search_repository(root: &Path, within: &str, needle: &str, paths: &mut Vec<String>) -> Option<Vec<String>> {
    // Which applies to new files only: one that is part of the repository is always found.
    let generated: Vec<String> = SKIP_DIRS.iter().map(|dir| format!("--exclude={dir}/")).collect();
    let mut args = vec!["ls-files", "-coz", "--exclude-standard"];
    args.extend(generated.iter().map(String::as_str));
    let dir = root.join(within);
    let (_, out) = run_git(&dir, &args).filter(|(ok, _)| *ok)?;
    let full = |rel: &str| format!("{within}{rel}");
    paths.extend(out.split('\0').map(full).filter(|rel| rank(rel, needle).is_some()));
    // A clone that is no part of the repository is listed as a folder.
    let clones = out
        .split('\0')
        .filter_map(|rel| rel.strip_suffix('/').map(String::from));
    let inner = submodules(&dir).into_iter().chain(clones).map(|rel| full(&rel) + "/");
    Some(inner.filter(|rel| root.join(rel).join(".git").exists()).collect())
}

fn in_repository(root: &Path, needle: &str) -> Option<Found> {
    let mut paths = Vec::new();
    let mut inner = VecDeque::from(search_repository(root, "", needle, &mut paths)?);
    for _ in 0..MAX_NESTED {
        let Some(within) = inner.pop_front() else { break };
        inner.extend(search_repository(root, &within, needle, &mut paths).unwrap_or_default());
    }
    // Nothing: what git ignores, such as `.env`, may still be what is looked for.
    (!paths.is_empty()).then_some(Found {
        paths,
        complete: inner.is_empty(),
    })
}

fn in_folders(root: &Path, needle: &str) -> Found {
    let mut queue = VecDeque::from([root.to_path_buf()]);
    let mut paths = Vec::new();
    let mut visited = 0;
    while let Some(dir) = queue.pop_front() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            visited += 1;
            if visited > MAX_VISITS {
                return Found { paths, complete: false };
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if !SKIP_DIRS.contains(&entry.file_name().to_string_lossy().as_ref()) {
                    queue.push_back(path);
                }
                continue;
            }
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            if rank(&rel, needle).is_some() {
                paths.push(rel.into_owned());
            }
        }
    }
    Found { paths, complete: true }
}

pub(super) fn search_files(root: &Path, query: &str) -> Value {
    let needle = whole_syllables(query.to_lowercase());
    let mut found = in_repository(root, &needle).unwrap_or_else(|| in_folders(root, &needle));
    found.paths.sort_by_cached_key(|rel| rank(rel, &needle));
    // A file in conflict is listed once for each side, and a deleted one until it is committed.
    found.paths.dedup();
    let mut existing = found
        .paths
        .iter()
        .map(|rel| root.join(rel))
        .filter(|path: &PathBuf| path.symlink_metadata().is_ok_and(|m| !m.is_dir()));
    let entries: Vec<Value> = existing
        .by_ref()
        .take(MAX_RESULTS)
        .map(|path| entry_json(root, &path, false))
        .collect();
    json!({
        "root": root.to_string_lossy(),
        "dir": "",
        "entries": entries,
        "truncated": !found.complete || existing.next().is_some(),
    })
}
