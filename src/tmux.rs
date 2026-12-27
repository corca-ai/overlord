//! Thin wrappers around the tmux CLI. Called only on demand (a browser request).

#[cfg(not(test))]
use std::io::Write;
#[cfg(not(test))]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

#[cfg(test)]
pub(crate) mod fake;
pub mod link;

pub struct Pane {
    pub id: String,
    pub session: String,
    pub session_id: String,
    pub window: String,
    pub pane: String,
    pub top: u32,
    pub left: u32,
    pub pid: i32,
    pub path: String,
    pub window_name: String,
    pub title: String,
    pub bell: u64,
    /// It or something around it was given a name or a project: only then is it asked for its own.
    pub labelled: bool,
}

/// A tmux client that stays: in tests only one of the test's own server.
#[cfg(not(test))]
pub(crate) fn client() -> std::process::Command {
    Command::new(tmux_bin())
}

#[cfg(test)]
pub(crate) fn client() -> std::process::Command {
    fake::client()
}

pub(crate) fn tmux_bin() -> &'static str {
    static BIN: OnceLock<String> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Ok(p) = std::env::var("OVERLORD_TMUX") {
            return p;
        }
        for c in ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux", "/usr/bin/tmux"] {
            if std::path::Path::new(c).exists() {
                return c.to_string();
            }
        }
        "tmux".to_string()
    })
}

/// Runs a tmux command: through the lasting client if there is one and it may, which costs a
/// small part of a new process.
pub(crate) fn run(args: &[&str]) -> Result<String, String> {
    link::run(args).unwrap_or_else(|| run_new(args))
}

#[cfg(test)]
fn run_new(args: &[&str]) -> Result<String, String> {
    fake::answer(args)
}

#[cfg(not(test))]
fn run_new(args: &[&str]) -> Result<String, String> {
    run_with(args, Stdio::null())
}

/// What a command that tmux left unanswered fails with. It may have been carried out.
pub const NO_ANSWER: &str = "tmux did not answer";

/// Whether a command that failed so may have been carried out all the same.
pub(crate) fn may_have_run(error: &str) -> bool {
    error == NO_ANSWER
}

/// Whether tmux was asked in vain, which says nothing about what was asked for.
pub(crate) fn unanswered(error: &str) -> bool {
    may_have_run(error) || error.starts_with("tmux: ")
}

/// A server that hangs must not take the daemon with it, which has only so many workers.
#[cfg(not(test))]
fn run_with(args: &[&str], input: Stdio) -> Result<String, String> {
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(5);
    // -u: a launchd or systemd service has no UTF-8 locale; without it tmux rewrites tabs/non-ASCII to '_'.
    let mut command = Command::new(tmux_bin());
    command.arg("-u").args(args).stdin(input);
    let out = crate::daemon::output_within(&mut command, LIMIT).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => NO_ANSWER.to_string(),
        _ => format!("tmux: {e}"),
    })?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn ensure_bell_hook(server_pid: u64) {
    static HOOKED_PID: AtomicU64 = AtomicU64::new(0);
    if server_pid == 0 || HOOKED_PID.load(Ordering::Relaxed) == server_pid {
        return;
    }
    // Mark attempted even on error (e.g. tmux < 3.2 without indexed hooks) so we never
    // respawn a failing subprocess on every 2s poll.
    HOOKED_PID.store(server_pid, Ordering::Relaxed);
    if let Err(e) = run(&[
        "set-hook",
        "-g",
        "alert-bell[99]",
        "set-option -wqF @overlord_bell \"#{e|+:#{@overlord_bell},1}\"",
    ]) {
        eprintln!("overlord: tmux bell hook: {e}");
    }
}

macro_rules! labelled {
    () => {
        "#{||:#{!=:#{@overlord_name},},#{!=:#{@overlord_project},}}"
    };
}

/// A directory may be named with tabs and line breaks, but no path has two slashes in a row:
/// they tell where it begins and ends.
const PANE_FORMAT: &str = concat!(
    "#{pane_id}\t#{session_name}\t#{window_index}\t#{pane_index}\t#{pane_pid}\t#{window_name}\t#{session_id}\t#{pane_top}\t#{pane_left}\t#{@overlord_bell}\t",
    labelled!(),
    "\t#{pid}\t#{pane_title}\t//#{pane_current_path}//"
);
/// Whether a pane has a name or a project, be it an inherited one. The values themselves may hold anything.
#[cfg(test)]
pub(crate) const LABELLED: &str = labelled!();

/// None at all where tmux gives no answer, too.
pub fn list_panes() -> Vec<Pane> {
    panes().unwrap_or_default()
}

/// The panes, or nothing if tmux does not answer. Without a server there are none.
pub fn panes() -> Option<Vec<Pane>> {
    // Run every few seconds while a dashboard is open: report a failure (e.g. no server
    // running) when it starts or changes, not on every poll into an unrotated log.
    static LAST_ERROR: Mutex<String> = Mutex::new(String::new());
    let out = link::list_panes(PANE_FORMAT);
    let raw = {
        let mut last = LAST_ERROR.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match out {
            Ok(out) => {
                last.clear();
                out
            }
            Err(e) => {
                let ended = !unanswered(&e);
                if *last != e {
                    eprintln!("overlord: tmux list-panes: {e}");
                    *last = e;
                }
                return ended.then(Vec::new);
            }
        }
    };
    let (panes, server_pid) = parse_panes(&raw);
    if let Some(pid) = server_pid {
        ensure_bell_hook(pid);
    }
    Some(panes)
}

/// The panes, if that costs next to nothing.
pub fn glance() -> Option<Vec<Pane>> {
    link::list_panes_if_open(PANE_FORMAT).map(|raw| parse_panes(&raw).0)
}

fn parse_panes(out: &str) -> (Vec<Pane>, Option<u64>) {
    // Sessions in one group share their windows, so `-a` repeats those panes once
    // per session. A pane id names one PTY: keep its first listing.
    let mut seen = std::collections::HashSet::new();
    let mut server_pid = None;
    let panes = out
        .split("//\n")
        .filter_map(|record| {
            let (pane, server) = parse_pane(record)?;
            server_pid = server_pid.or(server);
            Some(pane)
        })
        .filter(|pane| seen.insert(pane.id.clone()))
        .collect();
    (panes, server_pid)
}

/// One pane, and the process of its server.
fn parse_pane(record: &str) -> Option<(Pane, Option<u64>)> {
    let (fields, path) = record.rsplit_once("\t//")?;
    let f: Vec<&str> = fields.splitn(13, '\t').collect();
    if f.len() < 13 {
        return None;
    }
    let pane = Pane {
        id: f[0].into(),
        session: f[1].into(),
        session_id: f[6].into(),
        window: f[2].into(),
        pane: f[3].into(),
        top: f[7].parse().ok()?,
        left: f[8].parse().ok()?,
        pid: f[4].parse().ok()?,
        path: path.into(),
        window_name: f[5].into(),
        title: f[12].into(),
        bell: f[9].parse().unwrap_or(0),
        labelled: f[10] == "1",
    };
    Some((pane, f[11].parse().ok()))
}

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct Cursor {
    pub x: u32,
    pub y: u32,
    pub visible: bool,
}

#[derive(serde::Serialize)]
pub struct Screen {
    pub cursor: Cursor,
    pub text: String,
    pub width: u32,
    pub height: u32,
    pub mouse: bool,
    pub mode: String,
}

pub const SCREEN_FORMAT: &str = "#{pane_width}|#{pane_height}|#{mouse_any_flag}|#{mouse_sgr_flag}|#{mouse_utf8_flag}|#{mouse_button_flag}|#{mouse_all_flag}|#{pane_mode}|#{scroll_position}|#{cursor_x}|#{cursor_y}|#{cursor_flag}|#{alternate_on}";
#[derive(Default)]
pub struct ScreenInfo {
    pub cursor: Cursor,
    pub width: u32,
    pub height: u32,
    pub mouse: bool,
    pub sgr: bool,
    pub utf8: bool,
    pub motion: bool,
    pub mode: String,
    pub scroll: u32,
    /// A program shows a screen of its own.
    pub alternate: bool,
}
impl ScreenInfo {
    /// First and last capture-pane rows actually shown, including copy-mode history.
    /// tmux 3.8's -M does not return the copy-mode view; offset by scroll_position.
    fn range(&self) -> (i64, i64) {
        (-(self.scroll as i64), self.height as i64 - 1 - self.scroll as i64)
    }
    /// capture-pane arguments for those rows.
    pub fn rows(&self) -> String {
        let (start, end) = self.range();
        format!("-S {start} -E {end}")
    }
    pub fn parse(s: &str) -> Result<Self, String> {
        let f: Vec<_> = s.trim_end().split('|').collect();
        if f.len() != 13 {
            return Err("invalid screen info".into());
        }
        let width: u32 = f[0].parse().map_err(|_| "invalid width")?;
        let height: u32 = f[1].parse().map_err(|_| "invalid height")?;
        let cx: u32 = f[9].parse().map_err(|_| "invalid cursor x")?;
        let cy: u32 = f[10].parse().map_err(|_| "invalid cursor y")?;
        Ok(Self {
            // VT100 pending-wrap leaves tmux cursor_x == pane_width; clamp into the grid.
            cursor: Cursor {
                x: cx.min(width.saturating_sub(1)),
                y: cy.min(height.saturating_sub(1)),
                visible: f[11] == "1" && f[7].is_empty(),
            },
            width,
            height,
            mouse: f[2] == "1",
            sgr: f[3] == "1",
            utf8: f[4] == "1",
            motion: f[5] == "1" || f[6] == "1",
            mode: f[7].into(),
            scroll: f[8].parse().unwrap_or(0),
            alternate: f[12] == "1",
        })
    }
}
pub fn screen_info(pane: &str) -> Result<ScreenInfo, String> {
    ScreenInfo::parse(&run(&["display-message", "-p", "-t", pane, SCREEN_FORMAT])?)
}
pub fn send_bytes(pane: &str, bytes: &[u8]) -> Result<(), String> {
    let hex: Vec<_> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut args = vec!["send-keys", "-H", "-t", pane];
    args.extend(hex.iter().map(String::as_str));
    run(&args).map(|_| ())
}

/// These rows of a pane, as `flags` have them.
fn capture_rows(pane: &str, flags: &[&str], (start, end): (i64, i64)) -> Result<String, String> {
    let (start, end) = (start.to_string(), end.to_string());
    let rows = ["-S", &start, "-E", &end, "-t", pane];
    run(&[&["capture-pane", "-p"], flags, &rows].concat())
}

fn capture_ansi(pane: &str, info: &ScreenInfo) -> Result<String, String> {
    let out = capture_rows(pane, &["-e", "-N"], info.range())?;
    Ok(out.strip_suffix('\n').unwrap_or(&out).to_string())
}

/// The text ends where the shown part of the pane does, which in copy mode is not its newest
/// row. What is above it is the shell's, not that of a program with a screen of its own.
fn capture_plain(pane: &str, lines: usize, info: &ScreenInfo) -> Result<String, String> {
    let (shown, end) = info.range();
    let above = if info.alternate {
        0
    } else {
        lines.saturating_sub(info.height as usize) as i64
    };
    let out = capture_rows(pane, &["-J"], (shown - above, end))?;
    let mut v: Vec<&str> = out.lines().map(|l| l.trim_end()).collect();
    while v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    Ok(v[v.len().saturating_sub(lines)..].join("\n"))
}

/// The shown rows whose line goes on in the next row, each with the number of blanks the line has
/// at the row's end. tmux tells only by joining them. None if the pane changed in between.
pub fn wrapped_rows(pane: &str) -> Result<Option<Vec<(usize, usize)>>, String> {
    let info = screen_info(pane)?;
    let rows = capture_rows(pane, &[], info.range())?;
    Ok(wraps_of(&rows, &capture_rows(pane, &["-J"], info.range())?))
}

fn wraps_of(rows: &str, joined: &str) -> Option<Vec<(usize, usize)>> {
    let blanks = |text: &str| text.len() - text.trim_start_matches(' ').len();
    let mut rows = rows.lines().map(|row| row.trim_end_matches(' ')).enumerate().peekable();
    let mut wraps = Vec::new();
    for line in joined.lines() {
        let mut rest = line.trim_end_matches(' ');
        loop {
            let (at, row) = rows.next()?;
            rest = rest.strip_prefix(row)?;
            if rest.is_empty() {
                break;
            }
            // A row of blanks alone tells nothing of how many are its own.
            let next = rows.peek()?.1;
            let own = if next.is_empty() {
                0
            } else {
                blanks(rest).checked_sub(blanks(next))?
            };
            wraps.push((at, own));
            rest = &rest[own..];
        }
    }
    Some(wraps)
}

/// ANSI snapshots preserve SGR, trailing spaces/backgrounds and physical pane rows:
/// always every row, the same view the live stream sends, because `height` and the
/// cursor describe the whole pane. `lines` limits only the plain-text form, which
/// retains the old joined/trimmed behavior (0 asks for no text at all).
pub fn capture(pane: &str, lines: usize, ansi: bool) -> Result<Screen, String> {
    let info = screen_info(pane)?;
    let text = if lines == 0 {
        String::new()
    } else if ansi {
        capture_ansi(pane, &info)?
    } else {
        capture_plain(pane, lines, &info)?
    };
    Ok(Screen {
        text,
        width: info.width,
        height: info.height,
        cursor: info.cursor,
        mouse: info.mouse,
        mode: info.mode,
    })
}

#[cfg(test)]
fn load_buffer(buf: &str, text: &str) -> Result<(), String> {
    fake::answer(&["load-buffer", "-b", buf, text]).map(|_| ())
}

#[cfg(not(test))]
fn load_buffer(buf: &str, text: &str) -> Result<(), String> {
    let (reader, mut writer) = std::io::pipe().map_err(|e| format!("tmux: {e}"))?;
    let text = text.to_string();
    // It ends with tmux, whose end of the pipe is the only one.
    let written = std::thread::Builder::new()
        .name("paste".into())
        .stack_size(256 * 1024)
        .spawn(move || writer.write_all(text.as_bytes()))
        .map_err(|e| format!("tmux: {e}"))?;
    run_with(&["load-buffer", "-b", buf, "-"], reader.into())?;
    let written = written.join().map_err(|_| "tmux: paste failed".to_string())?;
    written.map_err(|e| e.to_string())
}

/// Paste text (bracketed paste when the app enabled it) into a pane.
pub fn paste(pane: &str, text: &str) -> Result<(), String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let buf = format!(
        "overlord-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    // Without the text in a buffer nothing has been pasted yet.
    load_buffer(&buf, text).map_err(|e| format!("tmux: paste: {e}"))?;
    let pasted = run(&["paste-buffer", "-p", "-d", "-b", &buf, "-t", pane]).map(|_| ());
    // `-d` deletes only after a successful paste; never leave the text in a named buffer.
    if pasted.is_err() {
        let _ = run(&["delete-buffer", "-b", &buf]);
    }
    pasted
}

pub fn send_key(pane: &str, key: &str) -> Result<(), String> {
    run(&["send-keys", "-t", pane, key]).map(|_| ())
}

fn prefix_args<'a>(pane: &'a str, cmd: &str) -> Option<Vec<&'a str>> {
    Some(match cmd {
        "%" => vec!["split-window", "-h", "-t", pane, "-c", "#{pane_current_path}"],
        "\"" => vec!["split-window", "-v", "-t", pane, "-c", "#{pane_current_path}"],
        "z" => vec!["resize-pane", "-Z", "-t", pane],
        "x" => vec!["kill-pane", "-t", pane],
        "[" => vec!["copy-mode", "-t", pane],
        "n" => vec!["next-window", "-t", pane],
        "p" => vec!["previous-window", "-t", pane],
        "Up" => vec!["select-pane", "-t", pane, "-U"],
        "Down" => vec!["select-pane", "-t", pane, "-D"],
        "Left" => vec!["select-pane", "-t", pane, "-L"],
        "Right" => vec!["select-pane", "-t", pane, "-R"],
        _ => return None,
    })
}

fn next_pane_target<'a>(panes: &'a str, pane: &str) -> Option<&'a str> {
    let mut ids = panes.lines();
    ids.find(|id| *id == pane)?;
    ids.next().or_else(|| panes.lines().next())
}

fn select_next_pane(pane: &str) -> Result<(), String> {
    let out = run(&["list-panes", "-t", pane, "-F", "#{pane_id}"])?;
    let target = next_pane_target(&out, pane).ok_or_else(|| "unknown pane".to_string())?;
    run(&["select-pane", "-t", target]).map(|_| ())
}

/// The commands about the pane's window, which has to be named as such.
fn run_window_command(pane: &str, cmd: &str) -> Result<(), String> {
    let place = run(&[
        "display-message",
        "-p",
        "-t",
        pane,
        "#{session_id}: #{window_id} #{pane_id}",
    ])?;
    let mut place = place.split_whitespace();
    let (session, window, found) = (place.next(), place.next(), place.next());
    let (Some(session), Some(window), true) = (session, window, found == Some(pane)) else {
        return Err("unknown pane".into());
    };
    match cmd {
        "c" => run(&["new-window", "-a", "-t", window, "-c", "#{pane_current_path}"]),
        _ => run(&["break-pane", "-s", pane, "-t", session]),
    }
    .map(|_| ())
}

/// Runs a standard tmux `Ctrl+B` prefix command against `pane`, returning `None`
/// for keys that are not recognized tmux commands.
pub fn run_prefix_command(pane: &str, cmd: &str) -> Option<Result<(), String>> {
    if cmd == "o" {
        return Some(select_next_pane(pane));
    }
    if matches!(cmd, "c" | "!") {
        return Some(run_window_command(pane, cmd));
    }
    let args = prefix_args(pane, cmd)?;
    Some(run(&args).map(|_| ()))
}

#[cfg(test)]
mod prefix_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_joined_text_tells_which_rows_go_on() {
        let rows = "$ git commit\n -m \"so that\n it\"\n\nab\n한글\n한글\n";
        let joined = "$ git commit -m \"so that  it\"\n\nab\n한글 한글\n";
        assert_eq!(wraps_of(rows, joined), Some(vec![(0, 0), (1, 1), (5, 1)]));
        assert_eq!(wraps_of(rows, "another screen\n"), None);
        assert_eq!(wraps_of("", ""), Some(vec![]));
        let (apart, wide) = ("name\n\n   value\ngit a\ndd\n", "name             value\ngit add\n");
        let wraps = wraps_of(apart, wide).unwrap();
        assert_eq!(wraps.iter().map(|w| w.0).collect::<Vec<_>>(), [0, 1, 3]);
        assert_eq!(wraps[0].1 + wraps[1].1, 10);
    }
    #[test]
    fn panes_parse_titles_with_tabs_and_list_grouped_sessions_once() {
        let out = "%0\ta\t0\t0\t100\tzsh\t$0\t0\t0\t3\t1\t4200\tReady | one\ttwo\t///tab\tand\nline//\n\
                   %1\ta\t0\t1\t101\tzsh\t$0\t0\t40\t\t0\t4200\t\t/////\n\
                   %0\tb\t0\t0\t100\tzsh\t$1\t0\t0\t3\t1\t4200\tReady | one\ttwo\t///x//\n\
                   %2\tb\tbad\t////\n\
                   %3\tb\t1\t0\tnot-a-pid\tzsh\t$1\t0\t0\t0\t0\t4200\t\t///z//\n";
        let (panes, server_pid) = parse_panes(out);
        assert_eq!(server_pid, Some(4200));
        assert_eq!(
            panes
                .iter()
                .map(|p| (p.id.as_str(), p.session.as_str(), p.left, p.bell))
                .collect::<Vec<_>>(),
            vec![("%0", "a", 0, 3), ("%1", "a", 40, 0)]
        );
        assert_eq!(panes[0].title, "Ready | one\ttwo");
        assert!(panes[0].labelled && !panes[1].labelled);
        assert_eq!(
            (panes[0].path.as_str(), panes[1].path.as_str()),
            ("/tab\tand\nline", "/")
        );
        assert_eq!((panes[0].pid, panes[0].session_id.as_str()), (100, "$0"));
    }

    #[test]
    fn prefix_args_maps_standard_tmux_bindings() {
        assert_eq!(
            prefix_args("%3", "%"),
            Some(vec!["split-window", "-h", "-t", "%3", "-c", "#{pane_current_path}"])
        );
        assert_eq!(
            prefix_args("%3", "\""),
            Some(vec!["split-window", "-v", "-t", "%3", "-c", "#{pane_current_path}"])
        );
        assert_eq!(prefix_args("%3", "z"), Some(vec!["resize-pane", "-Z", "-t", "%3"]));
        assert_eq!(prefix_args("%3", "Up"), Some(vec!["select-pane", "-t", "%3", "-U"]));
        assert_eq!(prefix_args("%3", "o"), None);
        let panes = "%3\n%10\n%8\n";
        assert_eq!(next_pane_target(panes, "%3"), Some("%10"));
        assert_eq!(next_pane_target(panes, "%8"), Some("%3"));
        assert_eq!(next_pane_target(panes, "%1"), None);
        assert_eq!(prefix_args("%3", "a"), None);
    }
    #[test]
    fn screen_info_clamps_pending_wrap_cursor() {
        let info = ScreenInfo::parse("80|24|0|0|0|0|0|||80|23|1|0\n").unwrap();
        assert_eq!((info.cursor.x, info.cursor.y, info.cursor.visible), (79, 23, true));
    }
}
