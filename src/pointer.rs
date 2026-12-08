//! Bounded mouse gestures, never arbitrary escape sequences supplied by clients.
//! Native mouse-reporting apps receive clicks/wheel/drag. Otherwise wheel gestures
//! use tmux copy-mode; its screen is captured by Ghostty just like a live pane.
use crate::{live, tmux, viewport};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Tap,
    Down,
    Move,
    Up,
    Wheel,
    Follow,
    Reset,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gesture {
    pub viewer: String,
    pub action: Action,
    #[serde(default)]
    pub x: u32,
    #[serde(default)]
    pub y: u32,
    #[serde(default)]
    pub delta: i32,
    pub width: u32,
    pub height: u32,
}
#[derive(Default)]
struct Held {
    down: Option<(u32, u32)>,
    copy: bool,
}
fn held() -> &'static Mutex<HashMap<String, Held>> {
    static HELD: OnceLock<Mutex<HashMap<String, Held>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
}
fn report(info: &tmux::ScreenInfo, button: u32, x: u32, y: u32, release: bool) -> Result<Vec<u8>, String> {
    if info.sgr {
        return Ok(format!("\x1b[<{button};{};{}{}", x + 1, y + 1, if release { 'm' } else { 'M' }).into_bytes());
    }
    let mut bytes = b"\x1b[M".to_vec();
    for n in [if release { 3 } else { button } + 32, x + 33, y + 33] {
        if info.utf8 {
            let c = char::from_u32(n).ok_or("invalid mouse coordinate")?;
            bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            bytes.push(u8::try_from(n).map_err(|_| "legacy mouse coordinate exceeds 222")?);
        }
    }
    Ok(bytes)
}
fn copy_key(pane: &str, key: &str, count: u32) -> Result<(), String> {
    tmux::run(&["send-keys", "-X", "-N", &count.to_string(), "-t", pane, key]).map(|_| ())
}
fn send_follow(pane: &str, info: &tmux::ScreenInfo, state: &mut Held) -> Result<(), String> {
    if info.mode == "copy-mode" {
        copy_key(pane, "cancel", 1)?;
    }
    state.copy = false;
    Ok(())
}

fn send_copy_wheel(pane: &str, info: &tmux::ScreenInfo, state: &mut Held, delta: i32) -> Result<bool, String> {
    if !info.mode.is_empty() && info.mode != "copy-mode" {
        return Err("pane is in another tmux mode".into());
    }
    if info.mode.is_empty() {
        if delta >= 0 {
            return Ok(false);
        }
        // Not `-e`: with tmux 3.8 a detached-client `copy-mode -e` ignored
        // the first scroll. Leaving at the bottom is handled below instead.
        tmux::run(&["copy-mode", "-t", pane])?;
        state.copy = true;
    }
    if delta != 0 {
        copy_key(
            pane,
            if delta < 0 { "scroll-up" } else { "scroll-down" },
            delta.unsigned_abs(),
        )?;
    }
    if delta > 0 && state.copy && tmux::run(&["display-message", "-p", "-t", pane, "#{scroll_position}"])?.trim() == "0"
    {
        copy_key(pane, "cancel", 1)?;
        state.copy = false;
    }
    Ok(true)
}

fn mouse_bytes(info: &tmux::ScreenInfo, state: &mut Held, g: &Gesture) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    match g.action {
        Action::Tap => {
            bytes.extend(report(info, 0, g.x, g.y, false)?);
            bytes.extend(report(info, 0, g.x, g.y, true)?);
        }
        Action::Down => {
            bytes = report(info, 0, g.x, g.y, false)?;
            state.down = Some((g.x, g.y));
        }
        Action::Move if state.down.is_some() && info.motion => {
            bytes = report(info, 32, g.x, g.y, false)?;
            state.down = Some((g.x, g.y));
        }
        Action::Up if state.down.take().is_some() => bytes = report(info, 0, g.x, g.y, true)?,
        Action::Move | Action::Up => {}
        Action::Wheel => {
            let btn = if g.delta < 0 { 64 } else { 65 };
            for _ in 0..g.delta.unsigned_abs() {
                bytes.extend(report(info, btn, g.x, g.y, false)?);
            }
        }
        Action::Follow | Action::Reset => unreachable!(),
    }
    Ok(bytes)
}

fn send_mouse(pane: &str, info: &tmux::ScreenInfo, state: &mut Held, g: &Gesture) -> Result<(), String> {
    if !info.mouse || !info.mode.is_empty() {
        return Err("application mouse reporting is off".into());
    }
    let bytes = mouse_bytes(info, state, g)?;
    if !bytes.is_empty() {
        tmux::send_bytes(pane, &bytes)?;
    }
    Ok(())
}

pub fn send(g: Gesture) -> Result<(), String> {
    let target = viewport::target(&g.viewer)?;
    if matches!(g.action, Action::Reset) {
        cleanup_target(&g.viewer, Some(target));
        return Ok(());
    }
    let info = tmux::screen_info(&target.pane)?;
    if g.width != info.width || g.height != info.height {
        return Err("terminal size changed; retry gesture".into());
    }
    if g.x >= info.width || g.y >= info.height || !(-10..=10).contains(&g.delta) {
        return Err("pointer out of range".into());
    }
    let mut states = held().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if !viewport::is_active(&g.viewer) {
        return Err("viewer expired".into());
    }
    let state = states.entry(g.viewer.clone()).or_default();
    if matches!(g.action, Action::Follow) {
        send_follow(&target.pane, &info, state)?;
    } else if matches!(g.action, Action::Wheel) && (!info.mouse || !info.mode.is_empty()) {
        if !send_copy_wheel(&target.pane, &info, state, g.delta)? {
            return Ok(());
        }
    } else {
        send_mouse(&target.pane, &info, state, &g)?;
    }
    live::invalidate(&target.pane);
    Ok(())
}
/// Releases held buttons/history owned by a departing viewer. Never exits a mode
/// that was already open before this viewer started scrolling.
pub fn cleanup_target(viewer: &str, target: Option<live::Target>) {
    let Some(state) = held()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(viewer)
    else {
        return;
    };
    let Some(target) = target.filter(live::Target::alive) else {
        return;
    };
    if let Ok(info) = tmux::screen_info(&target.pane) {
        if state.copy && info.mode == "copy-mode" {
            let _ = copy_key(&target.pane, "cancel", 1);
        }
        if let Some((x, y)) = state.down {
            if info.mouse && info.mode.is_empty() {
                if let Ok(bytes) = report(
                    &info,
                    0,
                    x.min(info.width.saturating_sub(1)),
                    y.min(info.height.saturating_sub(1)),
                    true,
                ) {
                    let _ = tmux::send_bytes(&target.pane, &bytes);
                }
            }
        }
    }
    live::invalidate(&target.pane);
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
