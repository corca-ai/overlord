use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::Env;

pub(super) type RpcStep = (Value, Option<fn(&Value) -> bool>);

fn spawn_rpc_reader(stdout: ChildStdout) -> Receiver<Option<Value>> {
    let (tx, rx) = mpsc::sync_channel::<Option<Value>>(128);
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            let Ok(n) = reader.read_line(&mut line) else { break };
            if n == 0 {
                break;
            }
            if line.len() > 1024 * 1024 {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.is_object() && tx.send(Some(v)).is_err() {
                break;
            }
        }
        let _ = tx.send(None);
    });
    rx
}

fn wait_rpc_match(
    rx: &Receiver<Option<Value>>,
    deadline: Instant,
    matches: fn(&Value) -> bool,
) -> Result<Value, String> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("timeout".into());
        }
        match rx.recv_timeout(remaining) {
            Ok(Some(v)) if matches(&v) => return Ok(v),
            Ok(Some(_)) => {}
            Ok(None) => return Err("eof".into()),
            Err(_) => return Err("timeout".into()),
        }
    }
}

fn run_rpc_steps(stdin: &mut ChildStdin, rx: &Receiver<Option<Value>>, requests: &[RpcStep]) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut result = Value::Null;
    for (outgoing, matcher) in requests {
        let line = serde_json::to_string(outgoing).map_err(|e| e.to_string())?;
        writeln!(stdin, "{line}").map_err(|e| e.to_string())?;
        stdin.flush().map_err(|e| e.to_string())?;
        if let Some(matches) = matcher {
            result = wait_rpc_match(rx, deadline, *matches)?;
        }
    }
    Ok(result)
}

pub(super) fn rpc(env: &Env, program: &Path, args: &[&str], requests: &[RpcStep]) -> Result<Value, String> {
    let mut proc = Command::new(program)
        .args(args)
        .current_dir(&env.home)
        .env("PATH", &env.path_env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = proc.stdin.take().ok_or("missing stdin")?;
    let rx = spawn_rpc_reader(proc.stdout.take().ok_or("missing stdout")?);
    let outcome = run_rpc_steps(&mut stdin, &rx, requests);
    drop(stdin);
    let _ = proc.kill();
    let _ = proc.wait();
    outcome
}

fn curl_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

pub(super) fn curl_json(url: &str, token: &str, extra: &[&str]) -> Result<Value, String> {
    let mut config = format!(
        "url = {}\nheader = {}\n",
        curl_quote(url),
        curl_quote(&format!("Authorization: Bearer {token}"))
    );
    for h in extra {
        config.push_str("header = ");
        config.push_str(&curl_quote(h));
        config.push('\n');
    }
    let mut child = Command::new("curl")
        .args(["-fsS", "--max-time", "15", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout.len() > 512 * 1024 {
        return Err("usage unavailable".into());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}
