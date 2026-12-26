use crate::{live::Target, tmux};
use serde::Deserialize;

use super::geometry::{Geometry, geometry, left_half_done, mobile_policy_only, unchanged};
use super::registry::{
    Lease, Registry, ensure_activity_watcher, registry, release_all_leases, release_locked, release_or_stick_viewer,
    save, suspend_window_lease,
};

#[derive(Deserialize)]
pub struct Resize {
    #[serde(default)]
    pub viewer: String,
    pub cols: Option<u32>, // null releases the lease; no client-supplied pane/window commands
    pub rows: Option<u32>,
    /// With a release: the page has closed this viewer's stream for good.
    #[serde(default)]
    pub close: bool,
    /// With `close`: keep the resized layout alive across pane switches in Overlord.
    #[serde(default)]
    pub keep_size: bool,
    /// Release all detached/sticky leases (e.g. when leaving the terminal view or closing the tab).
    #[serde(default)]
    pub release_all: bool,
}

fn handoff_original(before: &Geometry, old: &Lease) -> Geometry {
    if geometry(&old.pane).is_ok_and(|now| unchanged(&now, &old.applied) || left_half_done(&now, old)) {
        return old.original.clone(); // Keep the original desktop layout through any number of handoffs.
    }
    let mut edited = before.clone();
    if mobile_policy_only(before, old) {
        edited.policy.clone_from(&old.original.policy);
    }
    edited // Preserve a newer desktop edit without adopting our own manual policy.
}

fn new_lease(viewer: &str, target: &Target, original: Geometry, applied: Geometry) -> Lease {
    Lease {
        owner: viewer.into(),
        pane: target.pane.clone(),
        session: target.session.clone(),
        sticky: false,
        due: false,
        wanted: (0, 0),
        last_touched: crate::now_ms(),
        original,
        applied,
    }
}

fn acquire_lease(r: &mut Registry, viewer: &str, target: &Target, before: &Geometry) -> Result<Option<Lease>, String> {
    let Some(lease) = r.windows.get(&before.window) else {
        return Ok(Some(new_lease(viewer, target, before.clone(), before.clone())));
    };
    if lease.owner == viewer {
        if !unchanged(before, &lease.applied) {
            return Err("desktop layout changed; reopen the terminal to resize again".into());
        }
        let mut next = lease.clone();
        next.sticky = false;
        next.due = false;
        next.last_touched = crate::now_ms();
        return Ok(Some(next));
    }
    let old = lease.clone();
    if r.viewer_order.get(viewer) <= r.viewer_order.get(&old.owner) {
        r.retired.insert(viewer.into());
        return Ok(None); // A delayed request must never steal the size back.
    }
    let original = handoff_original(before, &old);
    // One that has left already asks for nothing more.
    if r.viewers.contains_key(&old.owner) {
        r.retired.insert(old.owner);
    }
    Ok(Some(new_lease(viewer, target, original, before.clone())))
}

fn record_applied(r: &mut Registry, window: &str, pane: &str, lease: &mut Lease) -> Result<Geometry, String> {
    lease.applied = geometry(pane)?;
    lease.due = false;
    lease.last_touched = crate::now_ms();
    r.windows.insert(window.to_string(), lease.clone());
    save(r)?;
    Ok(lease.applied.clone())
}

fn target_window_size(working: &Geometry, cols: u32, rows: u32) -> (u32, u32) {
    // A pane may have been wider than its window for a moment.
    let grown = |window: u32, pane: u32, wanted: u32| (window + wanted).saturating_sub(pane).max(wanted);
    (
        grown(working.width, working.pane_width, cols),
        grown(working.height, working.pane_height, rows),
    )
}

fn apply_pane_resize(
    r: &mut Registry,
    target: &Target,
    before: &Geometry,
    lease: &mut Lease,
    (cols, rows): (u32, u32),
) -> Result<Option<(u32, u32)>, String> {
    let mut working = before.clone();
    if before.zoomed && before.active != target.pane {
        // The requested pane is hidden behind a different zoomed pane.
        // Unzoom temporarily without selecting a different window; restore
        // the original active/zoomed pane when the mobile lease ends.
        r.windows.insert(before.window.clone(), lease.clone());
        save(r)?; // fail closed if we cannot record how to restore
        tmux::run(&["resize-pane", "-Z", "-t", &before.active])?;
        working = record_applied(r, &before.window, &target.pane, lease)?;
    }
    let (width, height) = target_window_size(&working, cols, rows);
    // Should tmux stop to answer from here on, the lease tells what the window was to become.
    lease.due = true;
    lease.wanted = (width, height);
    r.windows.insert(before.window.clone(), lease.clone());
    save(r)?;
    let (width, height) = (width.to_string(), height.to_string());
    tmux::run(&["resize-window", "-t", &before.window, "-x", &width, "-y", &height])?;
    record_applied(r, &before.window, &target.pane, lease)?;
    if !working.zoomed {
        let (c, rw) = (cols.to_string(), rows.to_string());
        tmux::run(&["resize-pane", "-t", &target.pane, "-x", &c, "-y", &rw])?;
    }
    let applied = record_applied(r, &before.window, &target.pane, lease)?;
    if applied.pane_width != cols || applied.pane_height != rows {
        return Err("tmux layout cannot fit the requested pane size".to_string());
    }
    Ok(Some((cols, rows)))
}

fn commit_resize(
    r: &mut Registry,
    (viewer, target): (&str, &Target),
    before: &Geometry,
    mut lease: Lease,
    (cols, rows): (u32, u32),
) -> Result<Option<(u32, u32)>, String> {
    if before.pane_width == cols && before.pane_height == rows {
        r.windows.insert(before.window.clone(), lease);
        save(r)?;
        ensure_activity_watcher(r);
        return Ok(Some((cols, rows)));
    }
    // Shrink/grow the whole window by the selected pane's delta, then adjust that
    // pane exactly. Siblings stay in the split layout; no window selection swap.
    let result = apply_pane_resize(r, target, before, &mut lease, (cols, rows));
    if result.is_err() {
        release_locked(r, viewer);
    } else {
        ensure_activity_watcher(r);
    }
    result
}

fn resize_with_dimensions(
    r: &mut Registry,
    viewer: &str,
    target: &Target,
    cols: u32,
    rows: u32,
) -> Result<Option<(u32, u32)>, String> {
    if !(20..=1024).contains(&cols) || !(10..=512).contains(&rows) {
        return Err("viewport size out of range".into());
    }
    if !target.alive() {
        return Err("pane ended".into());
    }
    if r.retired.contains(viewer) {
        return Ok(None);
    }
    let before = geometry(&target.pane)?;
    let Some(lease) = acquire_lease(r, viewer, target, &before)? else {
        return Ok(None);
    };
    commit_resize(r, (viewer, target), &before, lease, (cols, rows))
}

/// The newest viewer takes sizing ownership; superseded viewers cannot reacquire it.
pub fn resize(req: Resize) -> Result<Option<(u32, u32)>, String> {
    let mut r = registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if req.release_all {
        release_all_leases(&mut r, &req.viewer);
        drop(r);
        if req.close && !req.viewer.is_empty() {
            crate::live::close(&req.viewer);
        }
        return Ok(None);
    }
    let target = r.viewers.get(&req.viewer).ok_or("viewer expired")?.clone();
    let Some(cols) = req.cols else {
        release_or_stick_viewer(&mut r, &req.viewer, req.keep_size);
        drop(r);
        if req.close {
            crate::live::close(&req.viewer);
        }
        return Ok(None);
    };
    let rows = req.rows.ok_or("rows required")?;
    resize_with_dimensions(&mut r, &req.viewer, &target, cols, rows)
}

/// Runs a tmux `Ctrl+B` prefix command serialized with viewport resize leases.
/// Layout-mutating commands suspend the window lease without retiring the viewer,
/// run the command on the real desktop geometry, then re-apply the viewer's size.
pub fn run_prefix_command(pane: &str, cmd: &str) -> Option<Result<(), String>> {
    if !matches!(cmd, "%" | "\"" | "c" | "x" | "z" | "!") {
        return tmux::run_prefix_command(pane, cmd);
    }
    let prior = {
        let mut r = registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        geometry(pane)
            .ok()
            .and_then(|g| suspend_window_lease(&mut r, &g.window))
    };
    let res = tmux::run_prefix_command(pane, cmd)?;
    if (res.is_err() || cmd != "x")
        && let Some(old) = prior.filter(|l| l.pane == pane)
    {
        let _ = resize(Resize {
            viewer: old.owner,
            cols: Some(old.applied.pane_width),
            rows: Some(old.applied.pane_height),
            release_all: false,
            keep_size: false,
            close: false,
        });
    }
    Some(res)
}
