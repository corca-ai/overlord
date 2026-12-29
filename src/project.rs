//! Read-only Git status/diff and bounded project file listing scoped to a pane's cwd.
mod search;

use search::search_files;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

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
const MAX_DIFF_BYTES: usize = 512 * 1024;
const MAX_STATUS_ENTRIES: usize = 300;

/// A page has stopped waiting by then, and its request must not hold a worker any longer.
const GIT_LIMIT: Duration = Duration::from_secs(20);

fn run_git(dir: &Path, args: &[&str]) -> Option<(bool, String)> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        // Looking must not lock the index: an agent's own `git add` would fail meanwhile.
        .args(["--no-optional-locks", "-c", "diff.autoRefreshIndex=false"])
        // Nor may it start a command that the repository's settings name.
        .args(["-c", "core.fsmonitor=false"])
        // Names in a diff as they are, not with every non-ASCII byte escaped.
        .args(["-c", "core.quotePath=false"])
        // A file is asked for by its name, and `[id].tsx` is one, not a pattern.
        .arg("--literal-pathspecs")
        .args(args)
        .stdin(Stdio::null());
    let out = crate::daemon::output_within(&mut git, GIT_LIMIT).ok()?;
    Some((out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// A plain patch, whatever the user has set up for their own terminal.
fn run_diff(root: &Path, args: &[&str]) -> Option<String> {
    let plain = ["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
    run_git(root, &[&plain, args].concat()).map(|(_, diff)| diff)
}

fn git_root(cwd: &Path) -> Option<PathBuf> {
    let (ok, out) = run_git(cwd, &["rev-parse", "--show-toplevel"])?;
    if !ok {
        return None;
    }
    std::fs::canonicalize(out.trim()).ok()
}

fn safe_rel_path(rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(p) => clean.push(p),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!clean.as_os_str().is_empty()).then_some(clean)
}

fn status_code(x: char, y: char) -> &'static str {
    match (x, y) {
        ('?', '?') => "?",
        ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => "U",
        ('A', _) => "A",
        ('D', _) | (_, 'D') => "D",
        ('R', _) => "R",
        _ => "M",
    }
}

/// `XY name`, as `status -z` gives it: the name is not quoted, whatever is in it.
fn split_status(record: &str) -> Option<(char, char, &str)> {
    let mut chars = record.chars();
    let (x, y) = (chars.next()?, chars.next()?);
    let rel = chars.as_str().strip_prefix(' ').filter(|rel| !rel.is_empty())?;
    Some((x, y, rel))
}

fn status_entry(root: &Path, (x, y, rel): (char, char, &str)) -> Value {
    let abs = root.join(rel);
    let previewable = abs.is_file() && crate::files::kind(&abs).is_some();
    json!({
        "path": rel,
        "abs": abs.to_string_lossy(),
        "status": status_code(x, y),
        "staged": x != ' ' && x != '?',
        "unstaged": y != ' ',
        "previewable": previewable,
    })
}

/// The branch and the changed files in the output of `status -z --branch`.
fn parse_status(root: &Path, out: &str) -> (String, Vec<Value>, bool) {
    let mut branch = String::new();
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut records = out.split('\0');
    while let Some(record) = records.next() {
        if let Some(rest) = record.strip_prefix("## ") {
            let name = rest.strip_prefix("No commits yet on ").unwrap_or(rest);
            branch = name.split("...").next().unwrap_or(name).to_string();
            continue;
        }
        let Some(change) = split_status(record) else { continue };
        // The name a file was moved or copied from follows as a record of its own.
        if matches!(change.0, 'R' | 'C') || matches!(change.1, 'R' | 'C') {
            records.next();
        }
        // A file taken out of the index but left on disk is told of twice: as deleted, then as new.
        if seen.insert(change.2) && files.len() < MAX_STATUS_ENTRIES {
            files.push(status_entry(root, change));
        }
    }
    (branch, files, seen.len() > MAX_STATUS_ENTRIES)
}

pub fn git_status(cwd: &Path) -> Value {
    let Some(root) = git_root(cwd) else {
        return json!({ "is_repo": false, "root": "", "branch": "", "files": [] });
    };
    let Some((ok, out)) = run_git(&root, &["status", "--porcelain=v1", "-z", "-uall", "--branch"]) else {
        return json!({ "is_repo": true, "root": root.to_string_lossy(), "branch": "", "files": [] });
    };
    if !ok {
        return json!({ "is_repo": true, "root": root.to_string_lossy(), "branch": "", "files": [] });
    }
    let (branch, files, more) = parse_status(&root, &out);
    json!({
        "is_repo": true,
        "root": root.to_string_lossy(),
        "branch": branch,
        "files": files,
        "more": more,
    })
}

fn truncate_utf8(s: &str, max_bytes: usize) -> (&str, bool) {
    if s.len() <= max_bytes {
        return (s, false);
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    (&s[..end], true)
}

fn is_untracked_previewable(root: &Path, clean: &Path, rel_str: &str) -> bool {
    let abs = root.join(clean);
    let Ok(meta) = std::fs::symlink_metadata(&abs) else {
        return false;
    };
    if !meta.file_type().is_file() || crate::files::kind(&abs).is_none() {
        return false;
    }
    let Ok(canon_root) = std::fs::canonicalize(root) else {
        return false;
    };
    let Ok(canon_abs) = std::fs::canonicalize(&abs) else {
        return false;
    };
    if !canon_abs.starts_with(&canon_root) {
        return false;
    }
    run_git(root, &["status", "--porcelain", "-uall", "--", rel_str])
        .is_some_and(|(_, s)| s.lines().any(|line| line.starts_with("?? ")))
}

fn resolve_git_rel(root: &Path, cwd: &Path, raw: &str) -> Option<PathBuf> {
    let candidate = if Path::new(raw).is_absolute() {
        let canon_root = std::fs::canonicalize(root).ok()?;
        let canon_file = std::fs::canonicalize(raw).ok()?;
        canon_file.strip_prefix(&canon_root).ok()?.to_path_buf()
    } else {
        let clean = safe_rel_path(raw)?;
        if cwd != root
            && let (Ok(canon_root), Ok(canon_cwd)) = (std::fs::canonicalize(root), std::fs::canonicalize(cwd))
            && let Ok(prefix) = canon_cwd.strip_prefix(&canon_root)
            && !prefix.as_os_str().is_empty()
            && root.join(prefix).join(&clean).exists()
        {
            prefix.join(clean)
        } else {
            clean
        }
    };
    if candidate.as_os_str().is_empty() || candidate.components().any(|c| c.as_os_str() == ".git") {
        return None;
    }
    Some(candidate)
}

fn committed_diff_since(root: &Path, rel_str: &str, since_ms: u64) -> Option<String> {
    let since_secs = (since_ms / 1000).to_string();
    let ask = |args: &[&str]| run_git(root, args).map(|(_, out)| out.trim().to_string());
    let head = ask(&["rev-parse", "HEAD"])?;
    let mut base = ask(&["rev-list", "--first-parent", "-n1", "--before", &since_secs, "HEAD"])?;
    // All commits are newer, unless the older ones were left out of the clone.
    if base.is_empty() && ask(&["rev-parse", "--is-shallow-repository"])? == "false" {
        base = empty_tree(root)?;
    }
    if base.is_empty() || base == head {
        return None;
    }
    let diff = run_diff(root, &[&base, &head, "--", rel_str])?;
    (!diff.is_empty()).then_some(diff)
}

fn empty_tree(root: &Path) -> Option<String> {
    let (ok, tree) = run_git(root, &["hash-object", "-t", "tree", "/dev/null"])?;
    ok.then(|| tree.trim().to_string())
}

/// The tree without files, which stands for the last commit where there is none yet.
fn nothing_committed(root: &Path) -> Option<String> {
    let (committed, _) = run_git(root, &["rev-parse", "--verify", "-q", "HEAD"])?;
    if committed { None } else { empty_tree(root) }
}

/// The name a file had before it was moved, if Git takes it for the same file.
fn moved_from(root: &Path, rel_str: &str) -> Option<String> {
    let moves = run_diff(root, &["-M", "-l200", "--diff-filter=R", "--name-status", "-z", "HEAD"])?;
    let fields: Vec<&str> = moves.split('\0').collect();
    let (changes, _) = fields.as_chunks::<3>();
    let change = changes.iter().find(|[_, _, new]| *new == rel_str);
    change.map(|[_, old, _]| old.to_string())
}

/// Its own repository, if a file belongs to a submodule or a worktree inside this one: the outer
/// one does not know how it changed.
fn inner_root(root: &Path, clean: &Path) -> Option<PathBuf> {
    let abs = root.join(clean);
    let folders = abs.ancestors().skip(1).take_while(|dir| *dir != root);
    let inner = folders.into_iter().find(|dir| dir.join(".git").exists())?;
    std::fs::canonicalize(inner).ok().filter(|dir| dir.starts_with(root))
}

fn uncommitted_diff(root: &Path, clean: &Path, rel_str: &str) -> String {
    let diff = |args: &[&str]| run_diff(root, args).unwrap_or_default();
    let mut tracked = diff(&["HEAD", "--", rel_str]);
    if tracked.contains("\nnew file mode ")
        && let Some(old) = moved_from(root, rel_str)
    {
        tracked = diff(&["-M", "HEAD", "--", &old, rel_str]);
    }
    if !tracked.is_empty() {
        return tracked;
    }
    if is_untracked_previewable(root, clean, rel_str) {
        return diff(&["--no-index", "--", "/dev/null", rel_str]);
    }
    nothing_committed(root).map_or(tracked, |empty| diff(&[&empty, "--", rel_str]))
}

/// How a file of this very repository changed, and whether that is committed already.
fn file_diff(root: &Path, clean: &Path, since_ms: Option<u64>) -> (String, bool) {
    let rel_str = clean.to_string_lossy();
    let diff = uncommitted_diff(root, clean, &rel_str);
    if !diff.is_empty() {
        return (diff, false);
    }
    let since = since_ms.filter(|&v| v > 0);
    let committed = since.and_then(|ms| committed_diff_since(root, &rel_str, ms));
    (committed.clone().unwrap_or_default(), committed.is_some())
}

/// How `rel` changed. A relative one is looked for in `cwd` first, as an agent names
/// files; with `from_root` it is one that `git_status` listed, and starts at the root.
pub fn git_diff(cwd: &Path, rel: &str, since_ms: Option<u64>, from_root: bool) -> Result<Value, String> {
    let root = git_root(cwd).ok_or_else(|| "not a git repository".to_string())?;
    let clean = resolve_git_rel(&root, if from_root { &root } else { cwd }, rel)
        .ok_or_else(|| "invalid file path".to_string())?;
    let rel_str = clean.to_string_lossy();
    let abs = root.join(&clean);
    let previewable = abs.is_file() && crate::files::kind(&abs).is_some();
    let inner = inner_root(&root, &clean);
    let own = inner.as_deref().unwrap_or(&root);
    let (diff, committed) = file_diff(own, abs.strip_prefix(own).unwrap_or(&clean), since_ms);
    let (body, truncated) = truncate_utf8(&diff, MAX_DIFF_BYTES);
    Ok(json!({
        "path": rel_str,
        "abs": abs.to_string_lossy(),
        "previewable": previewable,
        "diff": body,
        "truncated": truncated,
        "committed": committed,
    }))
}

fn entry_json(root: &Path, path: &Path, is_dir: bool) -> Value {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().into_owned();
    let previewable = !is_dir && crate::files::kind(path).is_some();
    json!({
        "name": name,
        "rel": rel,
        "path": path.to_string_lossy(),
        "is_dir": is_dir,
        "previewable": previewable,
    })
}

fn resolve_target_dir(root: &Path, dir: &str) -> Result<PathBuf, String> {
    if dir.is_empty() {
        return Ok(root.to_path_buf());
    }
    let clean = safe_rel_path(dir).ok_or_else(|| "invalid directory".to_string())?;
    let joined = std::fs::canonicalize(root.join(clean)).map_err(|e| e.to_string())?;
    if !joined.starts_with(root) || !joined.is_dir() {
        return Err("directory outside project".into());
    }
    Ok(joined)
}

/// Links count too, if they lead to a folder that may be opened.
fn is_folder(open: &dyn Fn(&Path) -> bool, entry: &std::fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| {
        kind.is_dir()
            || kind.is_symlink() && std::fs::canonicalize(entry.path()).is_ok_and(|real| open(&real) && real.is_dir())
    })
}

fn read_dir_entries(open: &dyn Fn(&Path) -> bool, root: &Path, target: &Path) -> Result<Vec<Value>, String> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(target).map_err(|e| e.to_string())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = is_folder(open, &entry);
        if is_dir && name == ".git" {
            continue;
        }
        if is_dir {
            dirs.push((name, entry.path()));
        } else {
            files.push((name, entry.path()));
        }
    }
    dirs.sort_by_key(|a| a.0.to_ascii_lowercase());
    files.sort_by_key(|a| a.0.to_ascii_lowercase());
    Ok(dirs
        .into_iter()
        .map(|(_, p)| entry_json(root, &p, true))
        .chain(files.into_iter().map(|(_, p)| entry_json(root, &p, false)))
        .collect())
}

/// What lies in the folder at the absolute path `dir`, wherever it is. Each entry is named by its
/// whole path, and what is hidden outside the project is neither opened nor told.
fn list_anywhere(root: &Path, dir: &str) -> Result<Value, String> {
    let target = std::fs::canonicalize(dir).map_err(|e| e.to_string())?;
    if !target.is_dir() || !crate::files::may_list(&target, root) {
        return Err("not a folder that is shown".into());
    }
    let open = |path: &Path| crate::files::may_list(path, root);
    let mut entries = read_dir_entries(&open, Path::new(""), &target)?;
    entries.retain(|entry| entry["path"].as_str().is_some_and(|path| open(Path::new(path))));
    Ok(json!({ "root": root.to_string_lossy(), "dir": target.to_string_lossy(), "entries": entries }))
}

/// `dir` is a folder of the project, or an absolute path.
pub fn list_files(cwd: &Path, dir: &str, query: &str) -> Result<Value, String> {
    let root = std::fs::canonicalize(cwd).map_err(|e| e.to_string())?;
    let trimmed_q = query.trim();
    if !trimmed_q.is_empty() {
        return Ok(search_files(&root, trimmed_q));
    }
    if dir.starts_with('/') {
        return list_anywhere(&root, dir);
    }
    let target = resolve_target_dir(&root, dir)?;
    let entries = read_dir_entries(&|path| path.starts_with(&root), &root, &target)?;
    let rel_dir = target
        .strip_prefix(&root)
        .unwrap_or(&target)
        .to_string_lossy()
        .into_owned();
    Ok(json!({ "root": root.to_string_lossy(), "dir": rel_dir, "entries": entries }))
}

#[cfg(test)]
mod tests;
