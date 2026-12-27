//! The name and the project a pane was given, as `tmux set -p @overlord_name engine` does.

use std::collections::HashMap;

use crate::tmux;

const MAX_CHARS: usize = 32;

/// What a pane is called. Only its own options count: a format would also show what it
/// inherits from its window, its session or the whole server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Label {
    pub name: Option<String>,
    pub project: Option<String>,
    /// Another pane of this host has the same name, so it tells nobody apart.
    pub duplicate: bool,
    /// Why a value that was given does not count.
    pub problem: Option<&'static str>,
}

/// Lower-case letters, digits, `-` and `_`, and neither of these two first: it is typed
/// into shells and stands beside an `@`.
pub(crate) fn is_name(value: &str) -> bool {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_');
    value.len() <= MAX_CHARS && value.chars().all(allowed) && !value.is_empty() && !value.starts_with(['-', '_'])
}

impl Label {
    pub(crate) fn of(pane: &str) -> Self {
        match tmux::run(&["show-options", "-p", "-t", pane]) {
            Ok(options) => Self::parse(&options),
            Err(_) => Self::default(),
        }
    }

    /// One option a line. tmux quotes a value that is more than a word, and no such value is valid.
    fn parse(options: &str) -> Self {
        let mut label = Self::default();
        for (option, value) in options.lines().filter_map(|line| line.split_once(' ')) {
            let (place, problem) = match option {
                "@overlord_name" => (&mut label.name, "invalid name"),
                "@overlord_project" => (&mut label.project, "invalid project"),
                _ => continue,
            };
            if is_name(value) {
                *place = Some(value.into());
            } else if !matches!(value, "" | "''" | "\"\"") {
                label.problem = Some(problem);
            }
        }
        label
    }
}

pub(crate) fn mark_duplicates<'a>(labels: impl Iterator<Item = &'a mut Label>) {
    let mut by_name: HashMap<String, Vec<&mut Label>> = HashMap::new();
    for label in labels {
        if let Some(name) = label.name.clone() {
            by_name.entry(name).or_default().push(label);
        }
    }
    for label in by_name.into_values().filter(|same| same.len() > 1).flatten() {
        label.duplicate = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::fake::Server;

    #[test]
    fn names_are_short_plain_words() {
        for good in ["engine", "0", "a-b_c", &"x".repeat(32)] {
            assert!(is_name(good), "{good}");
        }
        for bad in ["", "Engine", "-a", "_a", "a b", "a@m4", "엔진", &"x".repeat(33)] {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_pane_has_only_the_name_and_project_that_were_given_to_itself() {
        let Some(_server) = Server::start("label") else { return };
        let run = |args: &[&str]| tmux::run(args).unwrap();
        let labelled = || tmux::list_panes().iter().map(|p| p.labelled).collect::<Vec<_>>();
        run(&["split-window", "-t", "%0", "sleep 600"]);
        assert_eq!(labelled(), [false, false]);
        run(&["set", "-p", "-t", "%0", "@overlord_name", "engine"]);
        assert_eq!(labelled(), [true, false]);
        run(&["set", "-g", "@overlord_name", "everybody"]);
        run(&["set", "-w", "-t", "%0", "@overlord_project", "shop"]);
        assert_eq!(labelled(), [true, true]);
        let own = Label {
            name: Some("engine".into()),
            ..Label::default()
        };
        assert_eq!((Label::of("%0"), Label::of("%1")), (own, Label::default()));
        run(&["set", "-p", "-t", "%1", "@overlord_name", "Two words"]);
        run(&["set", "-p", "-t", "%1", "@overlord_project", "tools"]);
        let refused = Label::of("%1");
        assert_eq!((refused.name, refused.problem), (None, Some("invalid name")));
        assert_eq!(refused.project.as_deref(), Some("tools"));
        run(&["set", "-p", "-u", "-t", "%0", "@overlord_name"]);
        assert_eq!(Label::of("%0"), Label::default());
    }

    #[test]
    fn a_name_used_twice_is_marked_on_both_whatever_their_projects() {
        let label = |name: Option<&str>, project: &str| Label {
            name: name.map(String::from),
            project: Some(project.into()),
            ..Label::default()
        };
        let mut all = [
            label(Some("engine"), "shop"),
            label(Some("engine"), "tools"),
            label(Some("research"), "shop"),
            label(None, "shop"),
            label(None, "shop"),
        ];
        mark_duplicates(all.iter_mut());
        assert_eq!(all.map(|l| l.duplicate), [true, true, false, false, false]);
    }
}
