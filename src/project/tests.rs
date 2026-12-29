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
fn a_repository_without_a_commit_shows_what_is_staged() {
    let dir = crate::state_file("unborn");
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("first.rs"), "new\n").unwrap();
    git(&dir, &["add", "first.rs"]);
    assert_eq!(git_status(&dir)["branch"], "main");
    let diff = git_diff(&dir, "first.rs", None, true).unwrap();
    assert!(diff["diff"].as_str().unwrap().contains("+new"), "{diff}");
}

#[test]
fn a_name_that_looks_like_a_pattern_names_one_file() {
    let dir = repo();
    for name in ["[id].rs", "i.rs", ":x.rs"] {
        fs::write(dir.join(name), "old\n").unwrap();
    }
    commit(&dir, "2026-01-02T00:00:00Z");
    for name in ["[id].rs", "i.rs", ":x.rs"] {
        fs::write(dir.join(name), "new\n").unwrap();
    }
    for name in ["[id].rs", ":x.rs"] {
        let diff = git_diff(&dir, name, None, true).unwrap();
        assert_eq!(diff["diff"].as_str().unwrap().matches("+new").count(), 1, "{diff}");
    }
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
    let diff = |cwd: &Path, path: &str, since| git_diff(cwd, path, since, false).unwrap();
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
fn a_diff_is_a_plain_patch_whatever_the_user_has_configured() {
    let dir = repo();
    git(&dir, &["config", "color.ui", "always"]);
    git(&dir, &["config", "diff.external", "echo replaced"]);
    let diff = |path: &str, since| {
        let found = git_diff(&dir, path, since, false).unwrap();
        found["diff"].as_str().unwrap().to_string()
    };
    fs::write(dir.join("changed.rs"), "new\n").unwrap();
    fs::write(dir.join("loose.rs"), "loose\n").unwrap();
    assert!(diff("changed.rs", None).contains("\n-old\n+new\n"));
    assert!(diff("loose.rs", None).contains("\n+loose\n"));
    commit(&dir, "2026-02-01T00:00:00Z");
    assert!(diff("changed.rs", Some(1_768_000_000_000)).contains("\n-old\n+new\n"));
}

/// Git locks the index to write it, and an agent's `git add` fails while it is locked.
#[test]
fn looking_at_changes_leaves_the_index_alone() {
    use std::os::unix::fs::MetadataExt;
    let dir = repo();
    // The same content with another time is what makes git want to refresh its index.
    let touch = || {
        let kept = fs::File::options().write(true).open(dir.join("kept.rs")).unwrap();
        kept.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
            .unwrap();
    };
    let index = || fs::metadata(dir.join(".git/index")).unwrap().ino();
    let before = index();
    touch();
    assert_eq!(git_diff(&dir, "kept.rs", None, false).unwrap()["diff"], "");
    assert_eq!(index(), before, "diff");
    assert_eq!(changes(&git_status(&dir)), [""; 0]);
    assert_eq!(index(), before, "status");
}

#[test]
fn paths_outside_the_project_are_refused() {
    let dir = repo();
    for path in ["", "../x", "/etc/hosts", ".git/config", "a\0b", "."] {
        assert!(git_diff(&dir, path, None, false).is_err(), "{path:?}");
    }
    for folder in ["..", "/none", "none", "kept.rs", "sub/../.."] {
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
    // A link opens like the folder it leads to, unless that is outside the project.
    std::os::unix::fs::symlink("sub", dir.join("linked")).unwrap();
    std::os::unix::fs::symlink("/etc", dir.join("way-out")).unwrap();
    let listed = list_files(&dir, "", "").unwrap();
    let folders: Vec<_> = listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["is_dir"] == true)
        .collect();
    assert_eq!(
        folders.iter().map(|e| e["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["linked", "sub", "Zoo"]
    );
    let inner = list_files(&dir, "sub", "").unwrap();
    assert_eq!(
        (inner["dir"].as_str(), names(&inner["entries"], "rel")),
        (Some("sub"), vec!["sub/inner.rs".into()])
    );
}

#[test]
fn outside_the_project_a_folder_is_listed_but_nothing_hidden() {
    let around = fs::canonicalize(repo()).unwrap();
    let dir = around.join("sub");
    fs::create_dir_all(around.join(".secret/deep")).unwrap();
    fs::write(around.join(".token.json"), "").unwrap();
    std::os::unix::fs::symlink(".secret/deep", around.join("way-in")).unwrap();
    let at = |rel: &str| around.join(rel).to_string_lossy().into_owned();
    let listed = list_files(&dir, &at(""), "").unwrap();
    assert_eq!(
        names(&listed["entries"], "rel"),
        [at("sub"), at("changed.rs"), at("kept.rs"), at("way-in")]
    );
    assert_eq!(listed["entries"][3]["is_dir"], false, "it leads to a hidden folder");
    for hidden in [".secret", ".secret/deep", "way-in", "kept.rs"] {
        assert!(list_files(&dir, &at(hidden), "").is_err(), "{hidden:?}");
    }
    // The agent's own hidden folders are its project's, by whatever path they are asked for.
    let own = list_files(&around, &at(".secret"), "").unwrap();
    assert_eq!(names(&own["entries"], "rel"), [at(".secret/deep")]);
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

#[test]
fn a_changed_file_is_listed_by_its_own_name_and_its_diff_is_found_by_it() {
    let dir = repo();
    let awkward = ["한글.rs", "sp ace.rs", "q\"uote.rs", "a -> b.rs"];
    for name in awkward {
        fs::write(dir.join(name), "old\n").unwrap();
    }
    commit(&dir, "2026-01-02T00:00:00Z");
    for name in awkward {
        fs::write(dir.join(name), "new\n").unwrap();
        fs::write(dir.join("sub").join(name), "loose\n").unwrap();
    }
    git(&dir, &["mv", "kept.rs", "옮긴 -> 것.rs"]);
    let status = git_status(&dir);
    let mut listed = names(&status["files"], "path");
    listed.sort();
    let mut expected: Vec<String> = awkward.iter().map(|n| (*n).to_string()).collect();
    expected.extend(awkward.iter().map(|n| format!("sub/{n}")));
    expected.push("옮긴 -> 것.rs".into());
    expected.sort();
    assert_eq!(listed, expected);
    for file in status["files"].as_array().unwrap() {
        let name = file["path"].as_str().unwrap();
        let diff = git_diff(&dir, name, None, true).unwrap();
        assert!(file["previewable"] == true, "{name}");
        let mark = if file["status"] == "R" {
            "rename from kept.rs"
        } else {
            "\n+"
        };
        assert!(diff["diff"].as_str().unwrap().contains(mark), "{name}: {diff}");
    }
}

#[test]
fn a_diff_names_a_file_in_its_own_letters() {
    let dir = repo();
    fs::write(dir.join("한글.rs"), "new\n").unwrap();
    assert!(diff_of(&dir, "한글.rs", None).contains("+++ b/한글.rs"));
}

#[test]
fn a_listed_file_is_not_taken_for_its_namesake_in_the_terminals_folder() {
    let dir = repo();
    fs::write(dir.join("inner.rs"), "at the root\n").unwrap();
    fs::write(dir.join("sub/inner.rs"), "below\n").unwrap();
    let diff = |path, from_root| git_diff(&dir.join("sub"), path, None, from_root).unwrap();
    assert!(
        diff("inner.rs", true)["diff"]
            .as_str()
            .unwrap()
            .contains("+at the root")
    );
    assert!(diff("sub/inner.rs", true)["diff"].as_str().unwrap().contains("+below"));
    // Named by an agent that works in the folder, it is the file there.
    assert_eq!(diff("inner.rs", false)["path"], "sub/inner.rs");
}

fn search(dir: &Path, query: &str) -> (Vec<String>, bool) {
    let found = list_files(dir, "", query).unwrap();
    (names(&found["entries"], "rel"), found["truncated"] == true)
}

#[test]
fn a_search_in_a_repository_knows_every_file_and_puts_names_first() {
    let dir = repo();
    fs::create_dir_all(dir.join("lib/widget")).unwrap();
    for i in 0..120 {
        fs::write(dir.join(format!("lib/widget/f{i:03}.txt")), "").unwrap();
    }
    fs::write(dir.join("lib/widget.rs"), "").unwrap();
    commit(&dir, "2026-02-01T00:00:00Z");
    fs::write(dir.join("Widget-새것.md"), "").unwrap();
    let (found, more) = search(&dir, "widget");
    assert_eq!((found.len(), more), (80, true));
    assert_eq!(found[..2], ["lib/widget.rs", "Widget-새것.md"]);
    assert_eq!(search(&dir, "새것"), (vec!["Widget-새것.md".into()], false));
}

#[test]
fn a_search_leaves_out_what_is_gone_or_ignored_unless_nothing_else_matches() {
    let dir = repo();
    fs::write(dir.join("deleted.rs"), "").unwrap();
    fs::write(dir.join(".gitignore"), "*.env\nout/\n").unwrap();
    commit(&dir, "2026-02-01T00:00:00Z");
    fs::remove_file(dir.join("deleted.rs")).unwrap();
    fs::create_dir(dir.join("out")).unwrap();
    fs::write(dir.join("out/widget.js"), "").unwrap();
    fs::write(dir.join("widget.rs"), "").unwrap();
    fs::write(dir.join("local.env"), "").unwrap();
    assert_eq!(search(&dir, "deleted").0, [""; 0]);
    assert_eq!(search(&dir, "widget").0, ["widget.rs"]);
    assert_eq!(search(&dir, "local.env").0, ["local.env"]);
}

/// A repository of its own with one file, in a folder of another.
fn inner_repository(dir: &Path, file: &str) {
    fs::create_dir(dir).unwrap();
    git(dir, &["init", "-q"]);
    fs::write(dir.join(file), "").unwrap();
    commit(dir, "2026-02-01T00:00:00Z");
}

#[test]
fn a_search_enters_the_repositories_within_a_repository() {
    let dir = repo();
    inner_repository(&dir.join("module"), "gadget_a.rs");
    inner_repository(&dir.join("clone"), "gadget_b.rs");
    inner_repository(&dir.join("sub/deep"), "gadget_c.rs");
    fs::write(dir.join(".gitmodules"), "").unwrap();
    fs::write(dir.join("gadget_notes.md"), "").unwrap();
    git(&dir, &["add", ".gitmodules", "module", "sub/deep"]);
    assert_eq!(
        search(&dir.join("sub"), "gadget").0,
        ["deep/gadget_c.rs"],
        "from a folder"
    );
    let (mut found, more) = search(&dir, "gadget");
    found.sort();
    let all = [
        "clone/gadget_b.rs",
        "gadget_notes.md",
        "module/gadget_a.rs",
        "sub/deep/gadget_c.rs",
    ];
    assert_eq!((found, more), (all.map(String::from).to_vec(), false));
}

#[test]
fn a_file_untracked_but_kept_is_listed_once_and_a_cut_list_says_so() {
    let dir = repo();
    git(&dir, &["rm", "-q", "--cached", "kept.rs"]);
    let status = git_status(&dir);
    assert_eq!(names(&status["files"], "path"), ["kept.rs"]);
    assert_eq!(
        (&status["files"][0]["status"], &status["more"]),
        (&json!("D"), &json!(false))
    );
    for i in 0..MAX_STATUS_ENTRIES {
        fs::write(dir.join(format!("new{i}.rs")), "").unwrap();
    }
    let status = git_status(&dir);
    assert_eq!(status["files"].as_array().unwrap().len(), MAX_STATUS_ENTRIES);
    assert_eq!(status["more"], true);
}

#[test]
fn a_name_that_a_mac_took_apart_is_found_as_it_is_typed() {
    let dir = crate::test_dir::path().join("apart");
    fs::create_dir_all(&dir).unwrap();
    // 한글.txt with each syllable in two or three parts.
    let apart = "\u{1112}\u{1161}\u{11ab}\u{1100}\u{1173}\u{11af}.txt";
    fs::write(dir.join(apart), "").unwrap();
    for typed in ["한글", "한글.txt", "글", apart] {
        assert_eq!(search(&dir, typed).0.len(), 1, "{typed}");
    }
    assert!(search(&dir, "한그").0.is_empty());
}

fn diff_of(dir: &Path, file: &str, since: Option<u64>) -> String {
    let found = git_diff(dir, file, since, false).unwrap();
    assert_eq!(found["path"], file);
    found["diff"].as_str().unwrap().to_string()
}

#[test]
fn a_file_of_a_repository_within_is_compared_with_that_one() {
    let dir = repo();
    let worktree = ".claude/worktrees/w";
    git(&dir, &["worktree", "add", "-q", "-b", "side", worktree]);
    inner_repository(&dir.join("module"), "lib.rs");
    for file in [&format!("{worktree}/changed.rs"), "module/lib.rs"] {
        fs::write(dir.join(file), "new\n").unwrap();
        let diff = diff_of(&dir, file, None);
        assert!(diff.contains("+new") && !diff.contains("new file"), "{file}: {diff}");
    }
    fs::write(dir.join("module/fresh.rs"), "fresh\n").unwrap();
    assert!(diff_of(&dir, "module/fresh.rs", None).contains("+fresh"));
}

#[test]
fn a_moved_file_shows_only_what_changed_in_it() {
    let dir = repo();
    let body: String = (0..50).map(|i| format!("line {i}\n")).collect();
    fs::write(dir.join("long.rs"), &body).unwrap();
    commit(&dir, "2026-01-02T00:00:00Z");
    git(&dir, &["mv", "long.rs", "moved.rs"]);
    fs::write(dir.join("moved.rs"), body.replace("line 7\n", "line seven\n")).unwrap();
    let diff = diff_of(&dir, "moved.rs", None);
    assert!(diff.contains("rename from long.rs"), "{diff}");
    assert_eq!(diff.matches("\n+").count(), 2, "its header and one line: {diff}");
}

#[test]
fn what_the_first_commit_brought_and_what_git_hides_are_shown() {
    let dir = repo();
    let before_all = Some(1_700_000_000_000);
    assert!(diff_of(&dir, "kept.rs", before_all).contains("+old"));
    git(&dir, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(dir.join("loose.rs"), "loose\n").unwrap();
    assert!(diff_of(&dir, "loose.rs", None).contains("+loose"));
}

#[test]
fn looking_at_a_repository_starts_no_command_that_it_names() {
    let dir = repo();
    let ran = dir.with_file_name("ran");
    let command = format!("touch '{}'; cat", ran.display());
    fs::write(dir.join(".gitattributes"), "*.rs diff=x\n").unwrap();
    for setting in ["core.fsmonitor", "diff.x.textconv", "diff.x.command"] {
        git(&dir, &["config", setting, &command]);
    }
    fs::write(dir.join("changed.rs"), "new\n").unwrap();
    assert!(!names(&git_status(&dir)["files"], "path").is_empty());
    assert!(diff_of(&dir, "changed.rs", None).contains("+new"));
    assert!(!ran.exists());
}
