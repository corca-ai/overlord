use super::super::registry::{detect_active_sessions, handle_desktop_takeover, journal, watcher_tick};
use super::*;
use std::collections::{HashMap, HashSet};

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
    let clients = |mac: u32, own: u32| format!("mac\tattached\t{mac}\t$0\t@0\nown\tcontrol-mode\t{own}\t$0\t@0\n");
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

#[test]
fn a_window_tmux_was_silent_about_is_restored_later() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    fake::with(|t| t.silent = Some("display-message"));
    leave(&phone, false, false);
    drop(phone);
    assert_eq!(watcher_tick(true), Some(15_000), "it is still to be done");
    assert!(crate::state_file("viewports.json").exists());
    fake::with(|t| t.silent = None);
    assert_eq!(watcher_tick(true), None);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

#[test]
fn a_phone_that_returns_before_that_still_knows_the_size_of_the_desktop() {
    desktop(1);
    let (phone, next) = (viewer("%0"), viewer("%0"));
    size(&phone, 50, 30).unwrap();
    fake::with(|t| t.silent = Some("display-message"));
    leave(&phone, false, false);
    fake::with(|t| t.silent = None);
    size(&next, 60, 30).unwrap();
    assert_eq!(watcher_tick(true), Some(5_000));
    assert_eq!(pane_size("%0"), "60x30", "nothing is due any more");
    leave(&next, false, false);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

#[test]
fn a_restarted_daemon_keeps_what_it_could_not_restore() {
    desktop(1);
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    lock(registry()).windows.clear();
    fake::with(|t| t.silent = Some("display-message"));
    recover();
    assert!(crate::state_file("viewports.json").exists());
    fake::with(|t| t.silent = None);
    drop(phone);
    assert_eq!(watcher_tick(true), None);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

#[test]
fn a_key_pressed_in_a_session_that_shares_the_window_takes_the_size_back() {
    let Some(server) = fake::Server::start("group") else {
        return;
    };
    tmux::run(&["new-session", "-d", "-t", "work", "-s", "two"]).unwrap();
    let phone = viewer("%0");
    let before = pane_size("%0");
    size(&phone, 50, 30).unwrap();
    let places = tmux::run(&["list-windows", "-t", "two", "-F", "#{session_id} #{window_id}"]).unwrap();
    let places: HashSet<String> = places.split_whitespace().map(String::from).collect();
    assert!(!places.contains("$0"), "{places:?}");
    assert!(handle_desktop_takeover(&places));
    assert_eq!(pane_size("%0"), before);
    drop(server);
}

/// What becomes of the desktop when tmux hangs at a command of `act`, or right after it, and
/// answers again later.
fn after_a_hang(panes: usize, at: (&'static str, bool), act: impl FnOnce(&Viewer)) {
    desktop(panes);
    let before = windows();
    let phone = viewer("%0");
    size(&phone, 50, 30).unwrap();
    fake::with(|t| *(if at.1 { &mut t.hang_after } else { &mut t.silent }) = Some(at.0));
    act(&phone);
    fake::with(|t| (t.silent, t.hang_after) = (None, None));
    drop(phone);
    assert_eq!(watcher_tick(true), None, "{at:?}");
    assert_eq!(windows(), before, "{at:?}");
}

#[test]
fn a_hang_in_the_midst_of_sizing_or_restoring_leaves_nothing_behind() {
    for after in [false, true] {
        after_a_hang(1, ("resize-window", after), |phone| {
            size(phone, 60, 30).unwrap_err();
        });
        after_a_hang(1, ("resize-window", after), |_| {
            size(&viewer("%0"), 60, 30).unwrap_err();
        });
        after_a_hang(1, ("resize-window", after), |phone| leave(phone, false, false));
    }
    for (panes, command) in [(1, "set-option"), (2, "select-layout"), (2, "swap-pane")] {
        after_a_hang(panes, (command, false), |phone| leave(phone, false, false));
    }
}

#[test]
fn a_phone_that_returns_in_the_midst_of_restoring_does_not_take_our_pin_for_the_desktops() {
    desktop(1);
    let (phone, next) = (viewer("%0"), viewer("%0"));
    size(&phone, 50, 30).unwrap();
    fake::with(|t| t.silent = Some("set-option"));
    leave(&phone, false, false);
    fake::with(|t| t.silent = None);
    size(&next, 60, 30).unwrap();
    leave(&next, false, false);
    assert_eq!(windows(), [format!("{DESKTOP}%0")]);
}

fn keep_journal() {
    std::fs::copy(journal(), crate::state_file("kept")).unwrap();
}

#[test]
fn a_first_or_a_later_size_that_was_not_applied_before_a_crash_is_undone() {
    for (sized, applied) in [(false, false), (false, true), (true, false), (true, true)] {
        desktop(1);
        let before = windows();
        let phone = viewer("%0");
        if sized {
            size(&phone, 50, 30).unwrap();
        }
        // The daemon ends when tmux was asked, and leaves the journal as it was then.
        fake::with(|t| t.before = Some(("resize-window", keep_journal)));
        fake::with(|t| *(if applied { &mut t.hang_after } else { &mut t.silent }) = Some("resize-window"));
        size(&phone, 60, 30).unwrap_err();
        fake::with(|t| (t.silent, t.hang_after, t.before) = (None, None, None));
        std::fs::copy(crate::state_file("kept"), journal()).unwrap();
        lock(registry()).windows.clear();
        recover();
        assert_eq!(windows(), before, "{sized} {applied}");
    }
}
