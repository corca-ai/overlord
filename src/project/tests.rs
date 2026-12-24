use super::*;
use std::fs;

/// A repository with one commit: `kept.rs`, `changed.rs`, and `sub/inner.rs`.
fn repo() -> PathBuf {
    let dir = crate::state_file("repo");
    fs::create_dir_all(dir.join("sub")).unwrap();
    for name in ["kept.rs", "changed.rs", "sub/inner.rs"] {
        fs::write(dir.join(name), "old\n").unwrap();
    }
    git(&dir, &["init", "-q", "-b", "main"]);
    commit(&dir, "2026-01-01T00:00:00Z");
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let settings = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    let (ok, out) = run_git(dir, &[&settings, args].concat()).unwrap();
    assert!(ok, "git {args:?}: {out}");
}

fn commit(dir: &Path, date: &str) {
    git(dir, &["add", "-A"]);
    let hooks = ["-c", "core.hooksPath=/dev/null"];
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(hooks)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(["commit", "-q", "-m", "c"])
        .env("GIT_COMMITTER_DATE", date)
        .status();
    assert!(status.unwrap().success());
}

fn names(listed: &Value, key: &str) -> Vec<String> {
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e[key].as_str().unwrap().into())
        .collect()
}

/// Every change as `status path`, and whether it is staged, unstaged, or both.
fn changes(status: &Value) -> Vec<String> {
    let files = status["files"].as_array().unwrap().iter();
    let mut found: Vec<_> = files
        .map(|f| {
            let line = format!(
                "{} {} staged={} unstaged={}",
                f["status"], f["path"], f["staged"], f["unstaged"]
            );
            line.replace('"', "")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn status_names_each_change_and_how_far_it_got() {
    let dir = repo();
    fs::write(dir.join("changed.rs"), "new\n").unwrap();
    fs::write(dir.join("added.rs"), "new\n").unwrap();
    git(&dir, &["add", "added.rs"]);
    git(&dir, &["mv", "sub/inner.rs", "sub/moved.rs"]);
    fs::write(dir.join("loose.rs"), "new\n").unwrap();
    fs::remove_file(dir.join("kept.rs")).unwrap();
    let status = git_status(&dir.join("sub"));
    assert_eq!(
        (status["is_repo"].as_bool(), status["branch"].as_str()),
        (Some(true), Some("main"))
    );
    let found = changes(&status);
    assert_eq!(
        found,
        [
            "? loose.rs staged=false unstaged=true",
            "A added.rs staged=true unstaged=false",
            "D kept.rs staged=false unstaged=true",
            "M changed.rs staged=false unstaged=true",
            "R sub/moved.rs staged=true unstaged=false",
        ]
    );
}

#[test]
fn a_folder_without_a_repository_has_no_status() {
    let nowhere = crate::state_file("plain");
    fs::create_dir_all(&nowhere).unwrap();
    assert_eq!(git_status(&nowhere)["is_repo"], false);
}

#[test]
fn a_diff_covers_edited_new_and_just_committed_files() {
    let dir = repo();
    fs::write(dir.join("changed.rs"), "new\n").unwrap();
    fs::write(dir.join("loose.rs"), "loose\n").unwrap();
    let diff = |cwd: &Path, path: &str, since| git_diff(cwd, path, since).unwrap();
    assert!(
        diff(&dir, "changed.rs", None)["diff"]
            .as_str()
            .unwrap()
            .contains("-old\n+new")
    );
    assert!(
        diff(&dir, "loose.rs", None)["diff"]
            .as_str()
            .unwrap()
            .contains("+loose")
    );
    // Seen from a folder below the root, and by its absolute path.
    fs::write(dir.join("sub/inner.rs"), "new\n").unwrap();
    assert_eq!(diff(&dir.join("sub"), "inner.rs", None)["path"], "sub/inner.rs");
    let absolute = dir.join("sub/inner.rs");
    assert_eq!(diff(&dir, absolute.to_str().unwrap(), None)["path"], "sub/inner.rs");
    // An agent that commits its work leaves nothing to compare with HEAD.
    commit(&dir, "2026-02-01T00:00:00Z");
    assert_eq!(diff(&dir, "changed.rs", None)["diff"], "");
    let january = 1_768_000_000_000;
    let since = diff(&dir, "changed.rs", Some(january));
    assert!(
        since["committed"] == true && since["diff"].as_str().unwrap().contains("+new"),
        "{since}"
    );
}

#[test]
fn paths_outside_the_project_are_refused() {
    let dir = repo();
    for path in ["", "../x", "/etc/hosts", ".git/config", "a\0b", "."] {
        assert!(git_diff(&dir, path, None).is_err(), "{path:?}");
    }
    for folder in ["..", "/etc", "none", "kept.rs", "sub/../.."] {
        assert!(list_files(&dir, folder, "").is_err(), "{folder:?}");
    }
    std::os::unix::fs::symlink("/etc", dir.join("way-out")).unwrap();
    assert!(list_files(&dir, "way-out", "").is_err());
}

#[test]
fn a_folder_lists_its_folders_first() {
    let dir = repo();
    fs::create_dir_all(dir.join("Zoo")).unwrap();
    let listed = list_files(&dir, "", "").unwrap();
    assert_eq!(
        names(&listed["entries"], "name"),
        ["sub", "Zoo", "changed.rs", "kept.rs"]
    );
    let inner = list_files(&dir, "sub", "").unwrap();
    assert_eq!(
        (inner["dir"].as_str(), names(&inner["entries"], "rel")),
        (Some("sub"), vec!["sub/inner.rs".into()])
    );
}

#[test]
fn a_search_looks_everywhere_but_in_what_was_generated() {
    let dir = repo();
    fs::create_dir_all(dir.join("node_modules")).unwrap();
    fs::write(dir.join("node_modules/inner.js"), "").unwrap();
    let found = list_files(&dir, "", " INNER ").unwrap();
    assert_eq!(names(&found["entries"], "rel"), ["sub/inner.rs"]);
}

#[test]
fn a_long_diff_is_cut_between_characters() {
    assert_eq!(truncate_utf8("가나다", 4), ("가", true));
    assert_eq!(truncate_utf8("abc", 3), ("abc", false));
}
