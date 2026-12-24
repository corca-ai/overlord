//! A real tmux for the tests that compare the model with it.

use super::{BACKEND, Backend, install};
use std::process::Command;

pub(super) fn on_socket(socket: &str) -> Command {
    let mut command = Command::new(crate::tmux::tmux_bin());
    command.env_remove("TMUX").args(["-u", "-L", socket, "-f", "/dev/null"]);
    command
}

pub(in crate::tmux) fn client() -> Command {
    BACKEND.with(|b| match &*b.borrow() {
        Backend::Socket(name) => on_socket(name),
        _ => Command::new("/usr/bin/false"),
    })
}

/// A real tmux server for one test, on a socket of its own.
pub(crate) struct Server {
    pub socket: String,
    path: String,
}

impl Server {
    /// `None` where there is no tmux, unless `OVERLORD_REQUIRE_TMUX` says there must be one.
    pub(crate) fn start(test: &str) -> Option<Self> {
        if Command::new(crate::tmux::tmux_bin()).arg("-V").output().is_err() {
            assert!(std::env::var_os("OVERLORD_REQUIRE_TMUX").is_none(), "tmux is missing");
            return None;
        }
        let socket = format!("overlord-test-{}-{test}", std::process::id());
        install(Backend::Socket(socket.clone()));
        let run = |args: &[&str]| crate::tmux::run(args).unwrap_or_else(|e| unreachable!("{args:?}: {e}"));
        run(&["new-session", "-d", "-s", "work", "-x", "120", "-y", "40", "sleep 600"]);
        let path = run(&["display-message", "-p", "#{socket_path}"]).trim().to_string();
        assert!(path.ends_with(&socket), "not the test's own server: {path}");
        let server = Self { socket, path };
        run(&["set-option", "-g", "status", "off"]);
        run(&["set-option", "-g", "default-size", "120x40"]);
        run(&["set-option", "-g", "default-command", "sleep 600"]);
        run(&["resize-window", "-t", "@0", "-x", "120", "-y", "40"]);
        run(&["set-option", "-wu", "-t", "@0", "window-size"]);
        Some(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // The last session takes the server with it.
        let listed = real(&self.socket, &["list-sessions", "-F", "#{session_id}"]).unwrap_or_default();
        for session in listed.lines() {
            let _ = real(&self.socket, &["kill-session", "-t", session]);
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(super) fn real(socket: &str, args: &[&str]) -> Result<String, String> {
    let out = on_socket(socket)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().into())
    }
}
