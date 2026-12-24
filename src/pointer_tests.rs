use super::*;
use crate::tmux::fake;
use std::collections::HashMap;

/// A viewer of the pane `%0`, whose program is as `vars` say.
fn viewer(vars: &[(&'static str, &'static str)]) -> viewport::Viewer {
    let mut model = fake::Fake::new();
    model.vars = vars.iter().copied().collect::<HashMap<_, _>>();
    fake::install(fake::Backend::Model(Box::new(model)));
    let pid = i32::try_from(std::process::id()).unwrap();
    let started = crate::procs::bsd_info(pid).unwrap().start_secs;
    let (pane, session) = ("%0".into(), "$0".into());
    viewport::Viewer::new(&live::Target {
        pane,
        session,
        pid,
        started,
    })
    .unwrap()
}

fn gesture(viewer: &viewport::Viewer, action: Action, (x, y): (u32, u32), delta: i32) -> Result<(), String> {
    let viewer = viewer.0.clone();
    send(Gesture {
        viewer,
        action,
        x,
        y,
        delta,
        width: 120,
        height: 40,
    })
}

/// What was sent since the last look: mouse reports as text, other commands as they are.
fn sent() -> Vec<String> {
    let log = fake::with(|t| std::mem::take(&mut t.log));
    let kept = log
        .iter()
        .filter(|l| l.starts_with("send-keys") || l.starts_with("copy-mode"));
    kept.map(|line| match line.strip_prefix("send-keys -H -t %0 ") {
        Some(hex) => hex
            .split(' ')
            .map(|b| u8::from_str_radix(b, 16).unwrap() as char)
            .collect::<String>()
            .replace('\x1b', "^"),
        None => line.clone(),
    })
    .collect()
}

const MOUSE: &[(&str, &str)] = &[
    ("mouse_any_flag", "1"),
    ("mouse_sgr_flag", "1"),
    ("mouse_button_flag", "1"),
];

#[test]
fn a_program_that_reads_the_mouse_gets_taps_drags_and_wheel() {
    let viewer = viewer(MOUSE);
    gesture(&viewer, Action::Tap, (4, 2), 0).unwrap();
    assert_eq!(sent(), ["^[<0;5;3M^[<0;5;3m"]);
    gesture(&viewer, Action::Move, (5, 2), 0).unwrap();
    assert_eq!(sent(), Vec::<String>::new(), "nothing is held yet");
    for (action, at) in [
        (Action::Down, (0, 0)),
        (Action::Move, (7, 0)),
        (Action::Up, (7, 1)),
        (Action::Up, (7, 1)),
    ] {
        gesture(&viewer, action, at, 0).unwrap();
    }
    assert_eq!(sent(), ["^[<0;1;1M", "^[<32;8;1M", "^[<0;8;2m"]);
    gesture(&viewer, Action::Wheel, (0, 0), -2).unwrap();
    gesture(&viewer, Action::Wheel, (0, 0), 1).unwrap();
    assert_eq!(sent(), ["^[<64;1;1M^[<64;1;1M", "^[<65;1;1M"]);
}

#[test]
fn a_button_held_by_a_leaving_viewer_is_let_go() {
    let viewer = viewer(MOUSE);
    gesture(&viewer, Action::Down, (3, 3), 0).unwrap();
    sent();
    gesture(&viewer, Action::Reset, (0, 0), 0).unwrap();
    assert_eq!(sent(), ["^[<0;4;4m"]);
}

#[test]
fn elsewhere_the_wheel_scrolls_through_history_and_leaves_it_at_the_bottom() {
    let viewer = viewer(&[("scroll_position", "3")]);
    gesture(&viewer, Action::Wheel, (0, 0), 2).unwrap();
    assert_eq!(sent(), Vec::<String>::new(), "already at the bottom");
    gesture(&viewer, Action::Wheel, (0, 0), -3).unwrap();
    assert_eq!(sent(), ["copy-mode -t %0", "send-keys -X -N 3 -t %0 scroll-up"]);
    fake::with(|t| t.mode = "copy-mode");
    gesture(&viewer, Action::Wheel, (0, 0), 1).unwrap();
    assert_eq!(sent(), ["send-keys -X -N 1 -t %0 scroll-down"]);
    fake::with(|t| t.vars.insert("scroll_position", "0"));
    gesture(&viewer, Action::Wheel, (0, 0), 2).unwrap();
    assert_eq!(
        sent(),
        ["send-keys -X -N 2 -t %0 scroll-down", "send-keys -X -N 1 -t %0 cancel"]
    );
}

#[test]
fn history_opened_at_the_desk_stays_open_when_the_viewer_leaves() {
    let viewer = viewer(&[]);
    fake::with(|t| t.mode = "copy-mode");
    gesture(&viewer, Action::Wheel, (0, 0), -1).unwrap();
    sent();
    gesture(&viewer, Action::Reset, (0, 0), 0).unwrap();
    assert_eq!(sent(), Vec::<String>::new());
    gesture(&viewer, Action::Follow, (0, 0), 0).unwrap();
    assert_eq!(
        sent(),
        ["send-keys -X -N 1 -t %0 cancel"],
        "asked to follow the output again"
    );
}

#[test]
fn gestures_for_another_screen_are_refused() {
    let viewer = viewer(&[]);
    assert!(
        gesture(&viewer, Action::Tap, (0, 0), 0)
            .unwrap_err()
            .contains("mouse reporting is off")
    );
    assert!(
        gesture(&viewer, Action::Tap, (120, 0), 0)
            .unwrap_err()
            .contains("out of range")
    );
    assert!(
        gesture(&viewer, Action::Wheel, (0, 0), 11)
            .unwrap_err()
            .contains("out of range")
    );
    fake::with(|t| t.mode = "tree-mode");
    assert!(
        gesture(&viewer, Action::Wheel, (0, 0), -1)
            .unwrap_err()
            .contains("another tmux mode")
    );
    fake::with(|t| t.vars.insert("pane_width", "80"));
    assert!(
        gesture(&viewer, Action::Tap, (0, 0), 0)
            .unwrap_err()
            .contains("size changed")
    );
    assert_eq!(sent(), Vec::<String>::new());
}

#[test]
fn mouse_encodings() {
    let mut info = tmux::ScreenInfo {
        sgr: true,
        ..Default::default()
    };
    assert_eq!(report(&info, 0, 94, 8, false).unwrap(), b"\x1b[<0;95;9M");
    assert_eq!(report(&info, 0, 94, 8, true).unwrap(), b"\x1b[<0;95;9m");
    info.sgr = false;
    assert_eq!(report(&info, 64, 2, 3, false).unwrap(), b"\x1b[M`#$");
    assert!(report(&info, 0, 223, 0, false).is_err());
    info.utf8 = true;
    assert_eq!(
        String::from_utf8(report(&info, 0, 94, 159, false).unwrap()).unwrap(),
        "\x1b[M \u{7f}\u{c0}"
    );
}
