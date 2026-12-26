//! What only a real tmux can say: whether it takes these commands.
use super::*;

fn windows() -> usize {
    run(&["list-panes", "-s", "-t", "$0", "-F", "#{window_id}"])
        .unwrap()
        .lines()
        .collect::<std::collections::HashSet<_>>()
        .len()
}

#[test]
fn tmux_takes_every_prefix_command() {
    let Some(_server) = fake::Server::start("prefix") else {
        return;
    };
    run(&["new-session", "-d", "-s", "other", "sleep 600"]).unwrap();
    for (key, after) in [
        ("c", 2),
        ("%", 2),
        ("!", 3),
        ("\"", 3),
        ("z", 3),
        ("o", 3),
        ("Up", 3),
        ("n", 3),
    ] {
        assert_eq!(run_prefix_command("%0", key), Some(Ok(())), "{key}");
        assert_eq!(windows(), after, "{key}");
    }
    assert!(run_prefix_command("%99", "c").unwrap().is_err());
}
