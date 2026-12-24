use super::super::registry::{detect_active_sessions, handle_desktop_takeover, watcher_tick};
use super::*;
use std::collections::HashMap;

const DESKTOP: &str = "$0 0 @0 120x40 0 [] ";

fn viewer(pane: &str) -> Viewer {
    Viewer::new(&target_of(pane)).unwrap()
}

fn layout() -> String {
    tmux::run(&["display-message", "-p", "-t", "@0", "#{window_layout}"]).unwrap()
}

#[test]
fn a_phone_borrows_the_size_and_gives_it_back() {
    desktop(2);
    let before = layout();
    let phone = viewer("%0");
    assert_eq!(size(&phone, 50, 30), Ok(Some((50, 30))));
    assert_eq!(pane_size("%0"), "50x30");
    assert!(windows()[0].contains("[manual]"), "{:?}", windows());
    // Turning the phone changes the size it has, not what the desktop gets back.
    assert_eq!(size(&phone, 90, 20), Ok(Some((90, 20))));
    leave(&phone, false, false);
    assert_eq!(windows(), [format!("{DESKTOP}%0 %1")]);
    assert_eq!(layout(), before);
}

#[test]
fn the_size_the_pane_has_already_changes_nothing() {
    desktop(1);
    let phone = viewer("%0");
    assert_eq!(size(&phone, 120, 40), Ok(Some((120, 40))));
    assert_eq!(fake::with(|t| t.ran("resize-")), 0);
}

#[test]
fn the_newest_viewer_owns_the_size_and_the_desktop_returns_after_the_last() {
    desktop(2);
    let (phone, tablet) = (viewer("%0"), viewer("%1"));
    size(&phone, 50, 30).unwrap();
    assert_eq!(size(&tablet, 80, 35), Ok(Some((80, 35))));
    // A late request of the older one must not take the size back.
    assert_eq!(size(&phone, 50, 30), Ok(None));
    assert_eq!(pane_size("%1"), "80x35");
    leave(&phone, false, false);
    assert_eq!(pane_size("%1"), "80x35");
    leave(&tablet, false, false);
    assert_eq!(windows(), [format!("{DESKTOP}%0 %1")]);
}

#[test]
fn an_older_viewer_that_comes_second_gets_nothing() {
    desktop(1);
    let (older, newer) = (viewer("%0"), viewer("%0"));
    size(&newer, 50, 30).unwrap();
    assert_eq!(size(&older, 90, 20), Ok(None));
    assert_eq!(pane_size("%0"), "50x30");
}

#[test]
fn a_change_made_at_the_desktop_stays() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    split(2);
    let refused = size(&phone, 60, 30).unwrap_err();
    assert!(refused.contains("desktop layout changed"), "{refused}");
    leave(&phone, false, false);
    assert_eq!(
        windows(),
        ["$0 0 @0 50x30 0 [] %0 %1"],
        "the split stays, the pinned size does not"
    );
}

#[test]
fn a_size_pinned_at_the_desktop_is_pinned_again() {
    desktop(1);
    tmux::run(&["resize-window", "-t", "@0", "-x", "100", "-y", "33"]).unwrap();
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    leave(&phone, false, false);
    assert_eq!(windows(), ["$0 0 @0 100x33 0 [manual] %0"]);
}

#[test]
fn the_size_can_outlive_its_viewer_until_all_are_released() {
    desktop(1);
    let (phone, next) = (viewer("%0"), viewer("%0"));
    size(&phone, 50, 30).unwrap();
    leave(&phone, true, false);
    drop(phone);
    assert_eq!(pane_size("%0"), "50x30");
    leave(&next, false, true);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

#[test]
fn a_kept_size_nobody_uses_expires() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    leave(&phone, true, false);
    drop(phone);
    assert_eq!(watcher_tick(true), Some(15_000));
    assert_eq!(pane_size("%0"), "50x30", "it is recent");
    lock(registry()).windows.values_mut().for_each(|l| l.last_touched = 0);
    assert_eq!(watcher_tick(true), None);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

#[test]
fn a_key_pressed_at_the_desktop_takes_the_size_back() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    let clients = |mac: u32, own: u32| format!("mac\tattached\t{mac}\t$0\nown\tcontrol-mode\t{own}\t$0\n");
    let mut seen = HashMap::new();
    fake::with(|t| t.clients = clients(10, 10));
    assert!(
        detect_active_sessions(&mut seen).is_empty(),
        "nothing to compare with yet"
    );
    fake::with(|t| t.clients = clients(10, 20));
    assert!(
        detect_active_sessions(&mut seen).is_empty(),
        "Overlord's own client does not count"
    );
    fake::with(|t| t.clients = clients(11, 20));
    let active = detect_active_sessions(&mut seen);
    assert!(handle_desktop_takeover(&active), "no lease is left to watch");
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
    assert_eq!(size(&phone, 50, 30), Ok(None), "the phone does not take it again");
}

#[test]
fn a_session_at_work_elsewhere_leaves_the_size_alone() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    assert!(!handle_desktop_takeover(&["$7".to_string()].into()));
    assert_eq!(pane_size("%0"), "50x30");
}

#[test]
fn a_resize_tmux_refuses_is_undone() {
    desktop(2);
    let phone = viewer("%0");
    fake::with(|t| t.refuse = Some("resize-pane -t"));
    assert_eq!(size(&phone, 50, 30), Err("refused".into()));
    assert_eq!(windows(), [format!("{DESKTOP}%0 %1")]);
    assert!(lock(registry()).windows.is_empty());
}

#[test]
fn a_pane_behind_a_zoomed_one_is_shown_and_the_zoom_returns() {
    desktop(2);
    tmux::run(&["resize-pane", "-Z", "-t", "%1"]).unwrap();
    let phone = viewer("%0");
    assert_eq!(size(&phone, 50, 30), Ok(Some((50, 30))));
    assert_eq!(pane_size("%0"), "50x30");
    leave(&phone, false, false);
    assert_eq!(windows(), ["$0 0 @0 120x40 1 [] %0 %1"]);
}

#[test]
fn a_window_whose_leased_pane_closed_is_not_left_pinned() {
    desktop(2);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    tmux::run(&["kill-pane", "-t", "%0"]).unwrap();
    leave(&phone, false, false);
    assert!(windows()[0].contains("[] %1"), "{:?}", windows());
}

#[test]
fn a_restarted_daemon_restores_what_its_journal_names() {
    desktop(2);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    recover();
    assert_eq!(windows(), [format!("{DESKTOP}%0 %1")]);
    assert!(!crate::state_file("viewports.json").exists());
}

#[test]
fn a_split_from_the_phone_is_made_on_the_desktop_size() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    assert_eq!(run_prefix_command("%0", "%"), Some(Ok(())));
    assert_eq!(pane_size("%0"), "50x30", "the phone keeps its size");
    leave(&phone, false, false);
    assert_eq!(windows(), [format!("{DESKTOP}%0 %1")]);
    assert_eq!(run_prefix_command("%0", "?"), None);
}

#[test]
fn impossible_requests_are_refused() {
    desktop(1);
    let phone = viewer("%0");
    for (cols, rows) in [(19, 30), (1025, 30), (50, 9), (50, 513)] {
        assert_eq!(size(&phone, cols, rows), Err("viewport size out of range".into()));
    }
    let ended = Viewer::new(&Target {
        started: 1,
        ..target_of("%0")
    })
    .unwrap();
    assert_eq!(size(&ended, 50, 30), Err("pane ended".into()));
    assert_eq!(size(&Viewer("nobody".into()), 50, 30), Err("viewer expired".into()));
    assert_eq!(fake::with(|t| t.ran("resize-")), 0);
}
