use super::*;
use serde_json::json;

fn two_windows() {
    desktop(3);
    new_window();
}

fn moved(source: &str, target: &str, mode: &str) -> Vec<String> {
    move_pane(source, target, mode).unwrap_or_else(|e| unreachable!("{mode}: {e}"));
    windows()
}

#[test]
fn panes_of_one_window_change_places() {
    desktop(3);
    assert_eq!(moved("%0", "%2", "swap"), ["$0 0 @0 120x40 0 [] %2 %1 %0"]);
    assert_eq!(moved("%0", "%2", "before"), ["$0 0 @0 120x40 0 [] %0 %2 %1"]);
    assert_eq!(moved("%0", "%1", "after"), ["$0 0 @0 120x40 0 [] %2 %1 %0"]);
}

#[test]
fn a_pane_joins_another_window() {
    for (mode, expected) in [("before", "%0 %3"), ("after", "%3 %0"), ("join", "%3 %0")] {
        two_windows();
        assert_eq!(
            moved("%0", "%3", mode),
            [
                "$0 0 @0 120x40 0 [] %1 %2".into(),
                format!("$0 1 @1 120x40 0 [] {expected}")
            ]
        );
    }
}

#[test]
fn panes_of_two_windows_change_places() {
    two_windows();
    assert_eq!(
        moved("%1", "%3", "swap"),
        ["$0 0 @0 120x40 0 [] %0 %3 %2", "$0 1 @1 120x40 0 [] %1"]
    );
}

#[test]
fn a_pane_becomes_a_window_where_it_is_dropped() {
    two_windows();
    assert_eq!(moved("%1", "%1", "new-window").len(), 3);
    two_windows();
    assert_eq!(
        moved("%1", "%0", "window-before"),
        [
            "$0 0 @2 120x40 0 [] %1",
            "$0 1 @0 120x40 0 [] %0 %2",
            "$0 2 @1 120x40 0 [] %3"
        ]
    );
    two_windows();
    assert_eq!(
        moved("%3", "%0", "window-before"),
        ["$0 0 @1 120x40 0 [] %3", "$0 1 @0 120x40 0 [] %0 %1 %2"]
    );
    assert_eq!(
        moved("%3", "%0", "window-after"),
        ["$0 0 @0 120x40 0 [] %0 %1 %2", "$0 1 @1 120x40 0 [] %3"]
    );
}

#[test]
fn a_window_moves_to_another_session() {
    desktop(2);
    tmux::run(&["new-session", "-d", "-s", "other"]).unwrap();
    assert_eq!(
        moved("%1", "%2", "window-before"),
        [
            "$0 0 @0 120x40 0 [] %0",
            "$1 0 @2 120x40 0 [] %1",
            "$1 1 @1 120x40 0 [] %2"
        ]
    );
}

#[test]
fn moves_that_mean_nothing_are_refused_and_change_nothing() {
    two_windows();
    let before = windows();
    assert!(move_pane("%0", "%1", "join").is_err());
    assert!(move_pane("%3", "%3", "new-window").is_err());
    assert!(move_pane("%9", "%0", "swap").is_err());
    assert_eq!(windows(), before);
}

#[test]
fn a_move_gives_back_a_borrowed_size_first() {
    two_windows();
    let phone = Viewer::new(&target_of("%0")).unwrap();
    size(&phone, 50, 30).unwrap();
    assert_eq!(
        moved("%0", "%3", "after"),
        ["$0 0 @0 120x40 0 [] %1 %2", "$0 1 @1 120x40 0 [] %3 %0"]
    );
    assert_eq!(
        size(&phone, 50, 30),
        Ok(None),
        "the old viewer does not resize the new window"
    );
}

fn request(id: &str, kind: &str, target: Option<&str>, cwd: &str) -> Create {
    serde_json::from_value(json!({"request_id": id, "kind": kind, "target": target, "cwd": cwd})).unwrap()
}

#[test]
fn a_terminal_is_created_once_however_often_it_is_asked_for() {
    desktop(2);
    let tmp = std::env::temp_dir().to_string_lossy().into_owned();
    let first = || request("moves-test-0001", "pane", Some("%0"), &tmp);
    assert_eq!(create(first()), Ok("%2".into()));
    assert_eq!(create(first()), Ok("%2".into()));
    assert_eq!(
        windows(),
        ["$0 0 @0 120x40 0 [] %0 %2 %1"],
        "beside the pane it was asked from"
    );
    let other = request("moves-test-0001", "window", Some("%0"), &tmp);
    assert_eq!(create(other), Err("request id already used".into()));
    assert_eq!(
        create(request("moves-test-0002", "window", None, &tmp)),
        Ok("%3".into())
    );
    assert_eq!(windows()[1], "$0 1 @1 120x40 0 [] %3");
}

#[test]
fn a_terminal_that_cannot_be_created_is_refused() {
    desktop(1);
    for (request, why) in [
        (request("short", "pane", None, ""), "invalid request id"),
        (request("bad id with spaces", "pane", None, ""), "invalid request id"),
        (
            request("moves-test-0011", "session", None, ""),
            "invalid terminal options",
        ),
        (
            request("moves-test-0012", "pane", Some("0"), ""),
            "invalid terminal options",
        ),
        (
            request("moves-test-0013", "pane", Some("%9"), ""),
            "target pane disappeared",
        ),
        (
            request("moves-test-0014", "pane", None, "/no/such/folder"),
            "directory does not exist",
        ),
        (
            request("moves-test-0015", "pane", None, "/etc/hosts"),
            "not a directory",
        ),
    ] {
        assert_eq!(create(request), Err(why.into()));
    }
    assert_eq!(windows().len(), 1);
}

#[test]
fn a_silent_tmux_gets_no_session_for_a_new_window() {
    desktop(1);
    fake::with(|t| t.silent = Some("list-panes"));
    let asked = || request("moves-test-0016", "window", None, "");
    assert_eq!(create(asked()), Err(tmux::NO_ANSWER.into()));
    fake::with(|t| t.silent = None);
    assert_eq!(windows().len(), 1);
    assert!(create(asked()).is_ok());
}

#[test]
fn a_pane_gets_its_window_in_its_own_session() {
    for mode in ["new-window", "window-before"] {
        desktop(2);
        tmux::run(&["new-session", "-d", "-s", "used-last", "sleep 600"]).unwrap();
        move_pane("%1", "%0", mode).unwrap();
        let session = tmux::run(&["display-message", "-p", "-t", "%1", "#{session_id}"]).unwrap();
        assert_eq!(session.trim(), "$0", "{mode}");
    }
}
