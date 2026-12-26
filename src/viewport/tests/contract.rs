//! The other tests of this folder believe `tmux::fake`. This one makes sure they may: the
//! same steps on a real tmux, on a socket of its own, must leave the same windows.

use super::*;

fn note(seen: &mut Vec<String>, step: &str) {
    seen.push(format!("{step}: {}", windows().join(" | ")));
}

fn borrow_and_return(pane: &str, (cols, rows): (u32, u32)) {
    let layout = || tmux::run(&["display-message", "-p", "-t", pane, "#{window_layout}"]).unwrap();
    let before = layout();
    let phone = Viewer::new(&target_of(pane)).unwrap();
    assert_eq!(size(&phone, cols, rows), Ok(Some((cols, rows))));
    assert_eq!(pane_size(pane), format!("{cols}x{rows}"));
    leave(&phone, false, false);
    assert_eq!(layout(), before, "the desktop's layout is back to the cell");
}

const MOVES: [(&str, &str, &str); 9] = [
    ("%0", "%2", "swap"),
    ("%0", "%2", "before"),
    ("%0", "%1", "after"),
    ("%0", "%3", "before"),
    ("%1", "%3", "swap"),
    ("%2", "%1", "join"),
    ("%2", "%2", "new-window"),
    ("%2", "%3", "window-before"),
    ("%0", "%2", "window-after"),
];

/// Every kind of change Overlord makes, and what the windows are after each.
fn story() -> Vec<String> {
    let mut seen = Vec::new();
    split(3);
    new_window();
    note(&mut seen, "start");
    borrow_and_return("%1", (50, 30));
    note(&mut seen, "borrowed and returned");
    tmux::run(&["resize-pane", "-Z", "-t", "%2"]).unwrap();
    borrow_and_return("%0", (60, 25));
    note(&mut seen, "borrowed behind a zoomed pane");
    for (source, target, mode) in MOVES {
        move_pane(source, target, mode).unwrap_or_else(|e| unreachable!("{mode}: {e}"));
        note(&mut seen, mode);
    }
    // A dragged order survives being borrowed: panes no longer stand in index order.
    move_pane("%2", "%3", "after").unwrap();
    move_pane("%2", "%3", "swap").unwrap();
    borrow_and_return("%3", (50, 30));
    note(&mut seen, "borrowed after a drag");
    seen
}

#[test]
fn the_model_and_a_real_tmux_end_up_with_the_same_windows() {
    let Some(server) = fake::Server::start("windows") else {
        return;
    };
    let real = story();
    drop(server);
    *lock(registry()) = super::super::registry::Registry::default();
    desktop(1);
    for (model, real) in story().iter().zip(&real) {
        assert_eq!(model, real);
    }
}

#[test]
fn a_terminal_opens_in_a_folder_whose_name_tmux_could_take_for_a_format() {
    let Some(_server) = fake::Server::start("hash") else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("overlord-C#Projects-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    for kind in ["window", "pane"] {
        let pane = create(
            serde_json::from_value(serde_json::json!({
                "request_id": format!("hash-folder-{kind}"),
                "kind": kind,
                "target": "%0",
                "cwd": dir,
            }))
            .unwrap(),
        )
        .unwrap();
        // tmux 3.2 does not tell where a pane started, only where it is once its program runs.
        let place = "#{?pane_start_path,#{pane_start_path},#{pane_current_path}}";
        let opened = || tmux::run(&["display-message", "-p", "-t", &pane, place]).unwrap();
        let there = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            opened().trim() == dir.to_str().unwrap()
        });
        assert!(there, "{kind}: {}", opened());
    }
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn a_window_moved_from_the_phone_leaves_the_desktop_where_it_is() {
    let Some(_server) = fake::Server::start("order") else {
        return;
    };
    (0..3).for_each(|_| new_window());
    let shown = || tmux::run(&["display-message", "-p", "-t", "$0:", "#{window_id}"]).unwrap();
    for window in ["@2", "@0", "@3", "@1", "@0"] {
        tmux::run(&["select-window", "-t", &format!("$0:{window}")]).unwrap();
        for (source, target, mode) in [("%0", "%3", "window-after"), ("%2", "%1", "window-before")] {
            move_pane(source, target, mode).unwrap();
            assert_eq!(shown().trim(), window, "{source} {mode} {target}");
        }
    }
}

#[test]
fn a_window_that_two_sessions_have_stays_in_the_other_one() {
    let Some(_server) = fake::Server::start("linked") else {
        return;
    };
    (0..2).for_each(|_| new_window());
    let listed = |session: &str| {
        let raw = tmux::run(&["list-windows", "-t", session, "-F", "#{window_index}#{window_id}"]).unwrap();
        raw.split_whitespace().map(String::from).collect::<Vec<_>>()
    };
    tmux::run(&["new-session", "-d", "-s", "other", "-x", "120", "-y", "40"]).unwrap();
    tmux::run(&["link-window", "-d", "-s", "$0:@1", "-t", "other:7"]).unwrap();
    let other = listed("other");
    move_pane("%2", "%0", "window-before").unwrap();
    assert_eq!(listed("$0"), ["0@2", "1@0", "2@1"]);
    assert_eq!(listed("other"), other);
}
