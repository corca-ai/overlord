use crate::tmux;
use serde::{Deserialize, Serialize};

use super::registry::Lease;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct PaneSlot {
    pub(super) pane: String,
    pub(super) left: u32,
    pub(super) top: u32,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub(super) struct Geometry {
    pub(super) window: String,
    pub(super) server: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pane_width: u32,
    pub(super) pane_height: u32,
    pub(super) layout: String,
    pub(super) zoomed: bool,
    pub(super) active: String,
    #[serde(default)]
    pub(super) slots: Vec<PaneSlot>,
    pub(super) policy: String, // empty = inherited; restore inheritance, not just the effective value
}

fn json_layout_slots(v: &serde_json::Value, out: &mut Vec<PaneSlot>) {
    if let Some(children) = v.get("c").and_then(|c| c.as_array()) {
        for child in children {
            json_layout_slots(child, out);
        }
    } else if let Some(root) = v.get("L") {
        json_layout_slots(root, out);
    } else if let (Some(id), Some(x), Some(y)) = (
        v.get("I").and_then(|s| s.as_str()),
        v.get("x").and_then(|n| n.as_u64()).and_then(|n| u32::try_from(n).ok()),
        v.get("y").and_then(|n| n.as_u64()).and_then(|n| u32::try_from(n).ok()),
    ) && crate::live::valid_id(id, '%')
    {
        out.push(PaneSlot {
            pane: id.to_string(),
            left: x,
            top: y,
        });
    }
}

pub(super) fn layout_slots(layout: &str) -> Vec<PaneSlot> {
    if layout.trim_start().starts_with('{')
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(layout)
    {
        let mut slots = Vec::new();
        json_layout_slots(&v, &mut slots);
        if !slots.is_empty() {
            return slots;
        }
    }
    let tokens: Vec<_> = layout.split([',', '[', ']', '{', '}']).collect();
    tokens
        .windows(4)
        .filter_map(|fields| {
            let (width, height) = fields[0].split_once('x')?;
            width.parse::<u32>().ok()?;
            height.parse::<u32>().ok()?;
            Some(PaneSlot {
                left: fields[1].parse().ok()?,
                top: fields[2].parse().ok()?,
                pane: format!("%{}", fields[3].parse::<u32>().ok()?),
            })
        })
        .collect()
}

fn list_pane_slots(window: &str) -> Result<(String, Vec<PaneSlot>), String> {
    let panes = tmux::run(&[
        "list-panes",
        "-t",
        window,
        "-F",
        "#{pane_id}\t#{pane_left}\t#{pane_top}\t#{pane_active}",
    ])?;
    let mut active = String::new();
    let mut slots = Vec::new();
    for line in panes.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        if fields.len() != 4 {
            return Err("invalid tmux pane slots".into());
        }
        if fields[3] == "1" {
            active = fields[0].into();
        }
        if let (Ok(left), Ok(top)) = (fields[1].parse::<u32>(), fields[2].parse::<u32>()) {
            slots.push(PaneSlot {
                pane: fields[0].into(),
                left,
                top,
            });
        }
    }
    Ok((active, slots))
}

fn parse_u32_field(fields: &[&str], index: usize) -> Result<u32, String> {
    fields[index]
        .parse::<u32>()
        .map_err(|_| "invalid tmux size".to_string())
}

pub(super) fn geometry(pane: &str) -> Result<Geometry, String> {
    let fmt = "#{window_id}\t#{window_width}\t#{window_height}\t#{pane_width}\t#{pane_height}\t#{window_layout}\t#{window_zoomed_flag}\t#{pid}";
    let s = tmux::run(&["display-message", "-p", "-t", pane, fmt])?;
    let f: Vec<_> = s.trim_end().split('\t').collect();
    if f.len() != 8 || !crate::live::valid_id(f[0], '@') {
        return Err("invalid tmux geometry".into());
    }
    let (active, fallback_slots) = list_pane_slots(f[0])?;
    // window_layout retains unzoomed cell positions; fall back to list-panes if layout format is unknown.
    let mut slots = layout_slots(f[5]);
    if slots.is_empty() {
        slots = fallback_slots;
    }
    let policy = tmux::run(&["show-options", "-wqv", "-t", f[0], "window-size"])?;
    Ok(Geometry {
        window: f[0].into(),
        server: parse_u32_field(&f, 7)?,
        width: parse_u32_field(&f, 1)?,
        height: parse_u32_field(&f, 2)?,
        pane_width: parse_u32_field(&f, 3)?,
        pane_height: parse_u32_field(&f, 4)?,
        layout: f[5].into(),
        zoomed: f[6] == "1",
        active,
        slots,
        policy: policy.trim().into(),
    })
}

pub(super) fn unchanged(current: &Geometry, applied: &Geometry) -> bool {
    let mut current = current.clone();
    current.active.clone_from(&applied.active); // changing selection is not a layout edit
    if applied.slots.is_empty() {
        current.slots.clear();
    } // Journals written before slot tracking.
    current == *applied
}

pub(super) fn mobile_policy_only(current: &Geometry, lease: &Lease) -> bool {
    current.window == lease.applied.window
        && current.server == lease.applied.server
        && current.width == lease.applied.width
        && current.height == lease.applied.height
        && current.policy == "manual"
        && lease.applied.policy == "manual"
        && lease.original.policy != "manual"
}

/// Whether the window is as our sizing or restoring left it when tmux stopped to answer in the
/// midst of it: pinned by us, at the phone's size or already at the desktop's.
pub(super) fn left_half_done(current: &Geometry, lease: &Lease) -> bool {
    let size = |g: &Geometry| (g.width, g.height);
    lease.due
        && current.window == lease.applied.window
        && current.server == lease.applied.server
        && current.policy == "manual"
        && lease.original.policy != "manual"
        && [size(&lease.applied), lease.wanted, size(&lease.original)].contains(&size(current))
}

pub(super) fn ordered_panes(mut slots: Vec<PaneSlot>) -> Vec<String> {
    slots.sort_by_key(|s| (s.top, s.left));
    slots.into_iter().map(|s| s.pane).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(pane: &str, left: u32, top: u32) -> PaneSlot {
        PaneSlot {
            pane: pane.into(),
            left,
            top,
        }
    }

    #[test]
    fn layout_slots_include_nested_and_reordered_panes() {
        let slots = layout_slots("abcd,120x40,0,0{60x40,0,0[60x19,0,0,9,60x20,0,20,2],59x40,61,0,7}");
        assert_eq!(slots, vec![slot("%9", 0, 0), slot("%2", 0, 20), slot("%7", 61, 0)]);
        let json_slots = layout_slots(
            r#"{"V":2,"L":{"t":"h","w":260,"h":74,"x":0,"y":0,"c":[{"t":"p","w":130,"h":74,"x":0,"y":0,"a":true,"i":0,"I":"%2"},{"t":"p","w":129,"h":74,"x":131,"y":0,"i":1,"I":"%4"}]}}"#,
        );
        assert_eq!(json_slots, vec![slot("%2", 0, 0), slot("%4", 131, 0)]);
    }
}
