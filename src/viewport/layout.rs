use crate::tmux;
use serde::Deserialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

use super::geometry::{Geometry, geometry, ordered_panes};
use super::registry::{Registry, registry, release_window_leases};

fn apply_pane_order(first: &str, panes: &[String]) -> Result<(), String> {
    let mut slots = geometry(first)?.slots;
    slots.sort_by_key(|s| (s.top, s.left));
    for (position, pane) in panes.iter().enumerate() {
        let desired = slots
            .iter()
            .position(|s| &s.pane == pane)
            .ok_or("window panes changed while arranging")?;
        if position != desired {
            tmux::run(&["swap-pane", "-d", "-s", &slots[position].pane, "-t", pane])?;
            let displaced = slots[position].pane.clone();
            slots[position].pane = pane.clone();
            slots[desired].pane = displaced;
        }
    }
    Ok(())
}

/// Apply an equal layout, retaining the requested physical reading order even when
/// tmux's stable pane indices differ from their current positions.
fn arrange_panes(panes: &[String]) -> Result<(), String> {
    let Some(first) = panes.first() else {
        return Ok(());
    };
    let before = geometry(first)?;
    if before.slots.len() != panes.len() || !panes.iter().all(|p| before.slots.iter().any(|s| &s.pane == p)) {
        return Err("window panes changed while arranging".into());
    }
    if before.zoomed {
        tmux::run(&["resize-pane", "-Z", "-t", first])?;
    }
    let layout = if panes.len() <= 3 { "even-horizontal" } else { "tiled" };
    tmux::run(&["select-layout", "-t", &before.window, layout])?;
    apply_pane_order(first, panes)
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Create {
    request_id: String,
    kind: String,
    target: Option<String>,
    cwd: String,
}

fn validate_create(req: &Create) -> Result<(), String> {
    if req.request_id.len() < 8
        || req.request_id.len() > 80
        || !req.request_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("invalid request id".into());
    }
    if !matches!(req.kind.as_str(), "window" | "pane")
        || req.cwd.len() > 4096
        || req.cwd.contains('\0')
        || req.target.as_deref().is_some_and(|p| !crate::live::valid_id(p, '%'))
    {
        return Err("invalid terminal options".into());
    }
    Ok(())
}

fn resolve_create_cwd(raw_cwd: &str, base_path: Option<&str>) -> Result<String, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("home directory unavailable")?;
    let default = base_path.map_or_else(|| home.clone(), PathBuf::from);
    let path = if raw_cwd.is_empty() {
        default
    } else if raw_cwd == "~" {
        home
    } else if let Some(rest) = raw_cwd.strip_prefix("~/") {
        home.join(rest)
    } else {
        default.join(raw_cwd)
    };
    let path = std::fs::canonicalize(path).map_err(|_| "directory does not exist")?;
    if !path.is_dir() {
        return Err("not a directory".into());
    }
    path.to_str()
        .map(String::from)
        .ok_or_else(|| "unsupported directory name".into())
}

fn split_pane_detached(registry: &mut Registry, base_id: &str, cwd: &str) -> Result<String, String> {
    let before = geometry(base_id)?;
    release_window_leases(registry, &[&before.window])?;
    let mut ids = ordered_panes(geometry(base_id)?.slots);
    let index = ids.iter().position(|p| p == base_id).ok_or("target pane disappeared")? + 1;
    let args = [
        "split-window",
        "-d",
        "-h",
        "-t",
        base_id,
        "-c",
        cwd,
        "-P",
        "-F",
        "#{pane_id}",
    ];
    let pane = tmux::run(&args)?.trim().to_string();
    ids.insert(index, pane.clone());
    // The pane already exists. A later layout error must not report creation
    // as rejected and invite a duplicate; keep the useful default split.
    if let Err(e) = arrange_panes(&ids) {
        eprintln!("overlord: new pane layout: {e}");
    }
    Ok(pane)
}

fn spawn_terminal(registry: &mut Registry, kind: &str, base: Option<&tmux::Pane>, cwd: &str) -> Result<String, String> {
    // tmux takes the folder for a format, in which `#P` would be the number of the pane.
    let cwd = &cwd.replace('#', "##");
    if kind == "pane" {
        let base = base.ok_or("create a window first")?;
        return split_pane_detached(registry, &base.id, cwd);
    }
    let (cmd, flag, target) = match base {
        Some(base) => ("new-window", "-t", base.session_id.as_str()),
        None => ("new-session", "-s", "overlord"),
    };
    let out = tmux::run(&[cmd, "-d", flag, target, "-c", cwd, "-P", "-F", "#{pane_id}"])?;
    Ok(out.trim().into())
}

fn lookup_receipt(receipts: &VecDeque<(Create, String)>, req: &Create) -> Option<Result<String, String>> {
    let (old, pane) = receipts.iter().find(|(old, _)| old.request_id == req.request_id)?;
    Some(if old == req {
        Ok(pane.clone())
    } else {
        Err("request id already used".into())
    })
}

/// Detached creation leaves the desktop's selection alone. Serializing with
/// leases prevents a later viewer restore from undoing the newly split layout.
pub fn create(req: Create) -> Result<String, String> {
    static CREATED: Mutex<VecDeque<(Create, String)>> = Mutex::new(VecDeque::new());
    validate_create(&req)?;
    // Retrying a timed-out POST must not create a second window. Bound retained
    // receipts; a different body cannot reuse somebody else's request identifier.
    let mut receipts = CREATED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(existing) = lookup_receipt(&receipts, &req) {
        return existing;
    }
    let mut registry = registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Without an answer it would seem to have none, and get another session.
    let panes = tmux::panes().ok_or(tmux::NO_ANSWER)?;
    let base = match req.target.as_deref() {
        Some(id) => Some(panes.iter().find(|p| p.id == id).ok_or("target pane disappeared")?),
        None => panes.first(),
    };
    if req.kind == "pane" && base.is_none() {
        return Err("create a window first".into());
    }
    let cwd = resolve_create_cwd(&req.cwd, base.map(|p| p.path.as_str()))?;
    let pane = spawn_terminal(&mut registry, &req.kind, base, &cwd)?;
    if !crate::live::valid_id(&pane, '%') {
        return Err("tmux returned an invalid pane".into());
    }
    if receipts.len() == 128 {
        receipts.pop_front();
    }
    receipts.push_back((req, pane.clone()));
    Ok(pane)
}

fn list_session_windows(session_id: &str) -> Result<(Vec<i64>, Vec<String>), String> {
    let raw = tmux::run(&["list-windows", "-t", session_id, "-F", "#{window_id}\t#{window_index}"])?;
    let mut windows: Vec<(String, i64)> = raw
        .lines()
        .filter_map(|line| {
            let (id, idx) = line.split_once('\t')?;
            Some((id.to_string(), idx.parse::<i64>().ok()?))
        })
        .collect();
    windows.sort_by_key(|(_, idx)| *idx);
    let slots = windows.iter().map(|(_, idx)| *idx).collect();
    let order = windows.into_iter().map(|(id, _)| id).collect();
    Ok((slots, order))
}

/// Which window the session shows, where tmux tells.
fn shown_window(session_id: &str) -> Option<String> {
    let id = tmux::run(&["display-message", "-p", "-t", &format!("{session_id}:"), "#{window_id}"]).ok()?;
    Some(id.trim().to_string()).filter(|id| id.starts_with('@'))
}

/// Reorder windows in `session_id` so `moving_window` is placed before or after `target_window`.
fn reorder_windows(session_id: &str, moving_window: &str, target_window: &str, after: bool) -> Result<(), String> {
    let (slots, mut order) = list_session_windows(session_id)?;
    let from_pos = order
        .iter()
        .position(|id| id == moving_window)
        .ok_or("source window disappeared")?;
    let moving = order.remove(from_pos);
    let to_pos = order
        .iter()
        .position(|id| id == target_window)
        .ok_or("target window disappeared")?;
    order.insert(to_pos + usize::from(after), moving);
    let shown = shown_window(session_id);
    let placed = place_windows(session_id, &order, &slots);
    // tmux shows another window when the one it shows is moved, even to its own place, and who
    // types at the desktop would type into that.
    if let Some(shown) = shown.filter(|shown| shown_window(session_id).as_ref() != Some(shown)) {
        tmux::run(&["select-window", "-t", &format!("{session_id}:{shown}")])?;
    }
    placed
}

fn place_windows(session_id: &str, order: &[String], slots: &[i64]) -> Result<(), String> {
    // Move to collision-free temporary indices first, then into the session's original index slots.
    let temp_base = slots.iter().copied().max().unwrap_or(0) + 1000;
    // A window may be linked into other sessions, which keep it where they have it.
    for (i, win_id) in order.iter().enumerate() {
        let from = format!("{session_id}:{win_id}");
        let tmp_target = format!("{session_id}:{}", temp_base + i as i64);
        tmux::run(&["move-window", "-d", "-s", &from, "-t", &tmp_target])?;
    }
    for (win_id, slot) in order.iter().zip(slots.iter()) {
        let from = format!("{session_id}:{win_id}");
        let final_target = format!("{session_id}:{slot}");
        tmux::run(&["move-window", "-d", "-s", &from, "-t", &final_target])?;
    }
    Ok(())
}

fn pane_session_id(pane: &str) -> Result<String, String> {
    Ok(tmux::run(&["display-message", "-p", "-t", pane, "#{session_id}"])?
        .trim()
        .to_string())
}

/// Gives the pane a window of its own in its session. Left to itself, tmux takes the session it
/// thinks best, which is the one a desktop is attached to. Returns the new window.
fn break_out(source: &str) -> Result<String, String> {
    let session = format!("{}:", pane_session_id(source)?);
    let args = [
        "break-pane",
        "-d",
        "-s",
        source,
        "-t",
        &session,
        "-P",
        "-F",
        "#{window_id}",
    ];
    Ok(tmux::run(&args)?.trim().to_string())
}

fn break_or_take_window(source: &str, from_window: String, source_order: &mut Vec<String>) -> Result<String, String> {
    if source_order.len() <= 1 {
        return Ok(from_window);
    }
    source_order.retain(|pane| pane != source);
    let new_win = break_out(source)?;
    arrange_panes(source_order)?;
    Ok(new_win)
}

fn move_pane_to_window_slot(
    source: &str,
    target: &str,
    from: Geometry,
    to: &Geometry,
    after: bool,
) -> Result<(), String> {
    let mut source_order = ordered_panes(from.slots);
    if from.window == to.window && source_order.len() <= 1 {
        return Ok(());
    }
    let from_session = pane_session_id(source)?;
    let to_session = pane_session_id(target)?;
    let moving_window = break_or_take_window(source, from.window, &mut source_order)?;
    if from_session != to_session {
        let dest = format!("{to_session}:");
        tmux::run(&["move-window", "-d", "-s", &moving_window, "-t", &dest])?;
    }
    reorder_windows(&to_session, &moving_window, &to.window, after)
}

fn move_pane_to_new_window(source: &str, from: Geometry) -> Result<(), String> {
    let mut source_order = ordered_panes(from.slots);
    if source_order.len() <= 1 {
        return Err("pane is already in its own window".into());
    }
    source_order.retain(|pane| pane != source);
    break_out(source)?;
    arrange_panes(&source_order)
}

fn swap_pane_positions(source: &str, target: &str, from: Geometry, to: Geometry) -> Result<(), String> {
    let same_window = from.window == to.window;
    let mut source_order = ordered_panes(from.slots);
    let mut target_order = if same_window {
        Vec::new()
    } else {
        ordered_panes(to.slots)
    };
    for pane in &mut source_order {
        if pane == source {
            *pane = target.into();
        } else if same_window && pane == target {
            *pane = source.into();
        }
    }
    for pane in &mut target_order {
        if pane == target {
            *pane = source.into();
        }
    }
    tmux::run(&["swap-pane", "-d", "-s", source, "-t", target])?;
    arrange_panes(&source_order)?;
    arrange_panes(&target_order)
}

fn run_join_pane(source: &str, target: &str, before: bool) -> Result<(), String> {
    let mut h_args = vec!["join-pane", "-d", "-s", source, "-t", target, "-h"];
    if before {
        h_args.push("-b");
    }
    if tmux::run(&h_args).is_err() {
        // Fall back to a vertical split if horizontal space is too tight.
        let mut v_args = vec!["join-pane", "-d", "-s", source, "-t", target, "-v"];
        if before {
            v_args.push("-b");
        }
        tmux::run(&v_args)?;
    }
    Ok(())
}

fn insertion_index(destination: &[String], target: &str, mode: &str) -> Result<usize, String> {
    if mode == "join" {
        return Ok(destination.len());
    }
    let pos = destination
        .iter()
        .position(|p| p == target)
        .ok_or("target pane disappeared")?;
    Ok(pos + usize::from(mode == "after"))
}

fn join_or_reorder_pane(source: &str, target: &str, mode: &str, from: Geometry, to: Geometry) -> Result<(), String> {
    let same_window = from.window == to.window;
    if mode == "join" && same_window {
        return Err("pane is already in that window".into());
    }
    let mut source_order = ordered_panes(from.slots);
    let mut target_order = if same_window {
        Vec::new()
    } else {
        ordered_panes(to.slots)
    };
    source_order.retain(|pane| pane != source);
    let destination = if same_window {
        &mut source_order
    } else {
        &mut target_order
    };
    let index = insertion_index(destination, target, mode)?;
    destination.insert(index, source.into());
    if !same_window {
        run_join_pane(source, target, mode == "before")?;
    }
    arrange_panes(&source_order)?;
    arrange_panes(&target_order)
}

/// Serialize layout changes with resize leases, so later restoration cannot undo a move.
pub fn move_pane(source: &str, target: &str, mode: &str) -> Result<(), String> {
    let mut r = registry().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut from = geometry(source)?;
    let mut to = geometry(target)?;
    if release_window_leases(&mut r, &[&from.window, &to.window])? {
        from = geometry(source)?;
        to = geometry(target)?;
    }
    match mode {
        "window-before" | "window-after" => move_pane_to_window_slot(source, target, from, &to, mode == "window-after"),
        "new-window" => move_pane_to_new_window(source, from),
        "swap" => swap_pane_positions(source, target, from, to),
        _ => join_or_reorder_pane(source, target, mode, from, to),
    }
}
