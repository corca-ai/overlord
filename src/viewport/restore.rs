use crate::tmux;

use super::geometry::{Geometry, geometry, layout_slots, left_half_done, mobile_policy_only, unchanged};
use super::registry::{Lease, journal, reclaim_leases, registry};
use crate::fs_util::lock;

fn restore_policy(old: &Geometry) -> Result<(), String> {
    if old.policy.is_empty() {
        tmux::run(&["set-option", "-wu", "-t", &old.window, "window-size"])?;
    } else {
        tmux::run(&["set-option", "-w", "-t", &old.window, "window-size", &old.policy])?;
    }
    Ok(())
}

fn restore_manual_size(old: &Geometry, applied: &Geometry, cur_w: &str, cur_h: &str) -> Result<(), String> {
    // The user's own manual size: put it back only if ours is still in place.
    if cur_w == applied.width.to_string() && cur_h == applied.height.to_string() {
        let w = old.width.to_string();
        let h = old.height.to_string();
        tmux::run(&["resize-window", "-t", &old.window, "-x", &w, "-y", &h])?;
    }
    Ok(())
}

/// The leased pane closed, or was moved to another window, while its window lives
/// on. That window cannot be compared with what we applied any more, but it must
/// not stay pinned to a phone's size by our manual policy.
fn release_window(lease: &Lease) -> Result<(), String> {
    let (old, applied) = (&lease.original, &lease.applied);
    let fmt = "#{pid}\t#{window_id}\t#{window_width}\t#{window_height}";
    // The window may be gone with its last pane, or belong to another tmux server now.
    let found = match tmux::run(&["display-message", "-p", "-t", &old.window, fmt]) {
        Ok(found) => found,
        Err(e) if tmux::unanswered(&e) => return Err(e),
        Err(_) => return Ok(()),
    };
    let f: Vec<_> = found.trim_end().split('\t').collect();
    if f.len() != 4 || f[0] != applied.server.to_string() || f[1] != old.window {
        return Ok(());
    }
    let policy = tmux::run(&["show-options", "-wqv", "-t", &old.window, "window-size"])?;
    if policy.trim() != "manual" || applied.policy != "manual" {
        return Ok(()); // a later desktop choice wins
    }
    if old.policy == "manual" {
        return restore_manual_size(old, applied, f[2], f[3]);
    }
    restore_policy(old)
}

fn restore_slot_positions(old: &Geometry, current: &mut Geometry) -> Result<(), String> {
    // select-layout may assign pane IDs in index order rather than the saved positions.
    // Restore those positions explicitly, including layouts reordered by dragging.
    let slots = if old.slots.is_empty() {
        layout_slots(&old.layout)
    } else {
        old.slots.clone()
    };
    for slot in &slots {
        let at = current
            .slots
            .iter()
            .position(|p| p.left == slot.left && p.top == slot.top)
            .ok_or("restored layout slot missing")?;
        let desired = current
            .slots
            .iter()
            .position(|p| p.pane == slot.pane)
            .ok_or("restored pane missing")?;
        if at != desired {
            let displaced = current.slots[at].pane.clone();
            tmux::run(&["swap-pane", "-d", "-s", &displaced, "-t", &slot.pane])?;
            current.slots[at].pane.clone_from(&slot.pane);
            current.slots[desired].pane = displaced;
        }
    }
    Ok(())
}

fn restore_layout(lease: &Lease) -> Result<(), String> {
    let old = &lease.original;
    let (w, h) = (old.width.to_string(), old.height.to_string());
    tmux::run(&["resize-window", "-t", &old.window, "-x", &w, "-y", &h])?;
    tmux::run(&["select-layout", "-t", &old.window, &old.layout])?;
    let mut current = geometry(&lease.pane)?;
    restore_slot_positions(old, &mut current)?;
    if current.zoomed != old.zoomed {
        tmux::run(&["resize-pane", "-Z", "-t", &old.active])?;
    }
    Ok(())
}

pub(super) fn restore(lease: &Lease) -> Result<(), String> {
    let now = match geometry(&lease.pane) {
        Ok(now) if now.window == lease.applied.window => now,
        // It tells nothing about the window, which has to be looked at again.
        Err(e) if tmux::unanswered(&e) => return Err(e),
        _ => return release_window(lease),
    };
    // Do not undo a later desktop resize/split/zoom or a different pane/window.
    if !unchanged(&now, &lease.applied) && !left_half_done(&now, lease) {
        // A split/pane resize/zoom is a desktop layout edit, not a request to keep
        // our manual window-size policy. Explicit desktop window resizes still win.
        if mobile_policy_only(&now, lease) {
            restore_policy(&lease.original)?;
        }
        return Ok(());
    }
    // Always restore window-size policy even if layout/slot/zoom restoration partially fails,
    // so the desktop window is never left permanently pinned to `window-size manual`.
    let layout_res = restore_layout(lease);
    if layout_res.as_ref().is_err_and(|e| tmux::unanswered(e)) {
        return layout_res; // All of it is tried again, for which the policy has to tell that it is ours.
    }
    let policy_res = restore_policy(&lease.original);
    layout_res.and(policy_res)
}

/// On daemon restart, restore only layouts still matching our last recorded change.
/// A crash in the tiny interval between a tmux command and journal update is best-effort.
pub fn recover() {
    let Ok(bytes) = std::fs::read(journal()) else { return };
    let Ok(leases) = serde_json::from_slice::<Vec<Lease>>(&bytes) else {
        return;
    };
    let mut r = lock(registry());
    let keys: Vec<_> = leases.iter().map(|l| l.applied.window.clone()).collect();
    r.windows.extend(keys.iter().cloned().zip(leases));
    reclaim_leases(&mut r, keys, "viewport recovery", false);
    if r.windows.is_empty() {
        let _ = std::fs::remove_file(journal());
    }
}
