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
