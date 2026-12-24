//! What becomes of the desktop's windows when a phone borrows their size or a pane is moved.

use super::registry::registry;
use super::*;
use crate::fs_util::lock;
use crate::live::Target;
use crate::tmux::{self, fake};

mod contract;
mod leases;
mod moves;

fn target_of(pane: &str) -> Target {
    let pid = i32::try_from(std::process::id()).unwrap();
    Target {
        pane: pane.into(),
        session: "$0".into(),
        pid,
        started: crate::procs::bsd_info(pid).unwrap().start_secs,
    }
}

fn size(viewer: &Viewer, cols: u32, rows: u32) -> Result<Option<(u32, u32)>, String> {
    let (cols, rows) = (Some(cols), Some(rows));
    resize(Resize {
        viewer: viewer.0.clone(),
        cols,
        rows,
        close: false,
        keep_size: false,
        release_all: false,
    })
}

fn leave(viewer: &Viewer, keep_size: bool, release_all: bool) {
    let viewer = viewer.0.clone();
    resize(Resize {
        viewer,
        cols: None,
        rows: None,
        close: true,
        keep_size,
        release_all,
    })
    .unwrap();
}

/// Every window: index, id, size, zoom, whether it is pinned, and its panes as one reads them.
fn windows() -> Vec<String> {
    let format = "#{session_id} #{window_index} #{window_id} #{window_width}x#{window_height} #{window_zoomed_flag}\t#{pane_top}\t#{pane_left}\t#{pane_id}";
    let listed = tmux::run(&["list-panes", "-a", "-F", format]).unwrap();
    type Placed = (u32, u32, String);
    let mut found: Vec<(String, Vec<Placed>)> = Vec::new();
    for line in listed.lines() {
        let f: Vec<_> = line.split('\t').collect();
        let pane = (f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].to_string());
        match found.iter_mut().find(|(head, _)| head == f[0]) {
            Some((_, panes)) => panes.push(pane),
            None => found.push((f[0].into(), vec![pane])),
        }
    }
    found
        .into_iter()
        .map(|(head, mut panes)| {
            panes.sort();
            let window = head.split(' ').nth(2).unwrap();
            let policy = tmux::run(&["show-options", "-wqv", "-t", window, "window-size"]).unwrap();
            let panes: Vec<_> = panes.into_iter().map(|p| p.2).collect();
            format!("{head} [{}] {}", policy.trim(), panes.join(" "))
        })
        .collect()
}

fn pane_size(pane: &str) -> String {
    let format = "#{pane_width}x#{pane_height}";
    tmux::run(&["display-message", "-p", "-t", pane, format])
        .unwrap()
        .trim()
        .into()
}

/// `count` panes side by side in the first window.
fn desktop(count: usize) {
    fake::install(fake::Backend::Model(Box::new(fake::Fake::new())));
    split(count);
}

fn split(count: usize) {
    for pane in 1..count {
        tmux::run(&["split-window", "-d", "-h", "-t", &format!("%{}", pane - 1)]).unwrap();
        tmux::run(&["select-layout", "-t", "%0", "even-horizontal"]).unwrap();
    }
}

fn new_window() {
    tmux::run(&["new-window", "-d", "-t", "$0:", "-P", "-F", "#{pane_id}"]).unwrap();
}
