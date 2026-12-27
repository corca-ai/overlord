//! The commands agents use: `overlord list`, `send`, `wait` and the help that explains them.
//! All they do is ask the daemon of this host, which knows the agents and the other hosts.

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::help::{COLLABORATION, identity};
use crate::push_http::HttpClient;

const DONE: i32 = 0;
const FAILED: i32 = 1;
const MISUSED: i32 = 2;
const TIMED_OUT: i32 = 3;
const UNCONFIRMED: i32 = 4;

const SILENT_DAEMON: &str = "the daemon on this machine does not answer";
/// All other hosts together may take a little longer than one of them.
const LIST_PATIENCE_MS: i64 = 10_000;
/// Longer than the daemon gives another host, so that its word comes first.
const SEND_PATIENCE_MS: i64 = 20_000;
/// Help is read also where nothing answers.
const HELP_PATIENCE_MS: i64 = 1_500;
/// How long a wait outlives its daemon, which may be starting again.
const RESTART: Duration = Duration::from_secs(60);

/// Leaves word where the daemon of this account listens, for the commands to find it.
pub fn announce(listen: &str) {
    let word = json!({ "listen": listen });
    if let Err(e) = crate::fs_util::write_atomic(&crate::state_file("daemon.json"), word.to_string().as_bytes()) {
        eprintln!("overlord: daemon.json: {e}");
    }
}

fn daemon_url() -> String {
    let told = std::fs::read(crate::state_file("daemon.json")).ok();
    let told = told.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let listen = told.as_ref().and_then(|v| v["listen"].as_str());
    let port = listen.and_then(|l| l.rsplit(':').next()).unwrap_or("7377");
    format!("http://127.0.0.1:{port}")
}

fn say(problem: &str) {
    eprintln!("overlord: {problem}");
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// One agent as address, project and state, and what stands in the way of its address.
fn row(host: &str, agent: &Value) -> [String; 4] {
    let address = text(&agent["name"]).map_or("—".into(), |name| format!("{name}@{host}"));
    let place = format!("{} on {host}", agent["pane"].as_str().unwrap_or("?"));
    let remark = match (text(&agent["problem"]), agent["duplicate"] == true, address == "—") {
        (Some(problem), ..) => format!("({problem}: {place})"),
        (_, true, _) => format!("(duplicate name: {place})"),
        (_, _, true) => format!("(no address: {place})"),
        _ => String::new(),
    };
    let project = text(&agent["project"]).unwrap_or("—").into();
    [
        address,
        project,
        text(&agent["state"]).unwrap_or("unknown").into(),
        remark,
    ]
}

fn table(rows: &[[String; 4]]) -> String {
    let width = |column: usize| rows.iter().map(|r| r[column].chars().count()).max().unwrap_or(0);
    let widths = [width(0), width(1), width(2)];
    let line = |r: &[String; 4]| {
        let cells = r.iter().zip(widths).map(|(cell, w)| format!("{cell:<w$}  "));
        (cells.collect::<String>() + &r[3]).trim_end().to_string() + "\n"
    };
    rows.iter().map(line).collect()
}

/// What `list` prints, and the hosts it knows nothing of.
fn listing(answer: &Value) -> (String, Vec<&str>) {
    let (mut rows, mut silent) = (Vec::new(), Vec::new());
    for host in answer["hosts"].as_array().into_iter().flatten() {
        let name = host["host"].as_str().unwrap_or("?");
        match host["agents"].as_array() {
            Some(agents) => rows.extend(agents.iter().map(|a| row(name, a))),
            None => silent.push(name),
        }
    }
    (table(&rows), silent)
}

fn ask(path: &str, timeout_ms: i64) -> Option<Value> {
    let body = HttpClient::new()?.get(&(daemon_url() + path), timeout_ms)?;
    serde_json::from_slice(&body).ok()
}

enum Answer {
    Said(u16, Value),
    /// Nothing listens there, so nothing was done.
    Absent,
    /// The connection broke after the question was asked.
    Lost,
}

fn tell(path: &str, body: &Value, timeout_ms: i64) -> Answer {
    let Some(mut http) = HttpClient::new() else {
        return Answer::Absent;
    };
    let headers = ["Content-Type: application/json", "X-Overlord: 1"];
    let url = daemon_url() + path;
    match http.post(&url, &headers, body.to_string().as_bytes(), timeout_ms) {
        Ok((status, text)) => Answer::Said(status, serde_json::from_str(&text).unwrap_or_default()),
        Err(_) if http.was_sent() => Answer::Lost,
        Err(_) => Answer::Absent,
    }
}

/// How the daemon finds out which agent runs this command.
fn caller() -> Value {
    json!({ "pid": std::process::id(), "codex_thread": std::env::var("CODEX_THREAD_ID").ok() })
}

pub fn list() -> i32 {
    let Some(answer) = ask("/api/team?all=1", LIST_PATIENCE_MS) else {
        say(SILENT_DAEMON);
        return FAILED;
    };
    let (table, silent) = listing(&answer);
    print!("{table}");
    if table.is_empty() {
        say("no agents found");
    }
    for host in silent {
        say(&format!("could not ask {host}; its agents are not listed"));
    }
    DONE
}

fn is_address(address: &str) -> bool {
    address
        .split_once('@')
        .is_some_and(|(name, host)| !name.is_empty() && !host.is_empty())
}

/// Said by the daemon after it kept the message, or had another host keep it.
fn saved(to: &str, answer: &Value) -> i32 {
    let waiting = match answer["waiting"].as_bool() {
        Some(true) => "was waiting",
        Some(false) => "was not waiting",
        None => "waiting unknown",
    };
    let state = text(&answer["state"]).unwrap_or("unknown");
    println!("saved · {to} · {waiting} · last seen {state}");
    DONE
}

fn not_saved(reason: &str) -> i32 {
    say(&format!("not saved: {reason}"));
    FAILED
}

fn unconfirmed(reason: &str) -> i32 {
    say(&format!("not confirmed: {reason}"));
    UNCONFIRMED
}

pub fn send(args: &[String]) -> i32 {
    let [to, message] = args else {
        say("usage: overlord send NAME@HOST 'message'   (quote the message)");
        return MISUSED;
    };
    if !is_address(to) {
        say("a full address is needed, such as engine@m4; see `overlord list`");
        return MISUSED;
    }
    let body = json!({ "caller": caller(), "to": to, "text": message });
    match tell("/api/team/send", &body, SEND_PATIENCE_MS) {
        Answer::Said(200, answer) => saved(to, &answer),
        Answer::Said(_, answer) => {
            let tell = if answer["unconfirmed"] == true {
                unconfirmed
            } else {
                not_saved
            };
            tell(text(&answer["error"]).unwrap_or("no reason given"))
        }
        Answer::Absent => not_saved(SILENT_DAEMON),
        Answer::Lost => unconfirmed("the daemon stopped to answer; the message may have been saved"),
    }
}

/// `90s`, `30m`, `2h`, or `0`.
fn duration(text: &str) -> Option<Duration> {
    if text == "0" {
        return Some(Duration::ZERO);
    }
    let split = text.len().checked_sub(1).filter(|at| text.is_char_boundary(*at))?;
    let (number, unit) = text.split_at(split);
    let seconds = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        _ => return None,
    };
    let number: u32 = number.parse().ok()?;
    Some(Duration::from_secs(u64::from(number) * seconds))
}

fn timeout(args: &[String]) -> Option<Option<Duration>> {
    match args {
        [] => Some(None),
        [flag, value] if flag == "--timeout" => duration(value).map(Some),
        [one] => duration(one.strip_prefix("--timeout=")?).map(Some),
        _ => None,
    }
}

/// Only what was printed as a whole is given up by the daemon.
fn print_messages(answer: &Value) -> i32 {
    let mut out = std::io::stdout().lock();
    let messages = answer["text"].as_str().unwrap_or_default();
    if out.write_all(messages.as_bytes()).and_then(|()| out.flush()).is_err() {
        return FAILED;
    }
    let printed = tell("/api/team/printed", &answer["receipt"], HELP_PATIENCE_MS);
    if !matches!(printed, Answer::Said(200, v) if v["ok"] == true) {
        say("these messages may be shown again by the next wait");
    }
    DONE
}

/// Asks once for what there is until `until`. No answer means that the daemon went away.
fn wait_once(until: Option<Instant>) -> Answer {
    let left = until.map(|at| at.saturating_duration_since(Instant::now()).as_millis());
    let left = left.map(|ms| i64::try_from(ms).unwrap_or(i64::MAX / 2));
    let body = json!({ "caller": caller(), "timeout_ms": left });
    // The daemon keeps the time; this side only does not wait for ever for one that hangs.
    tell("/api/team/wait", &body, left.map_or(0, |ms| ms + SEND_PATIENCE_MS))
}

pub fn wait(args: &[String]) -> i32 {
    let Some(timeout) = timeout(args) else {
        say("usage: overlord wait [--timeout 30m]   (s, m or h; 0 looks once)");
        return MISUSED;
    };
    let until = timeout.map(|t| Instant::now() + t);
    // Since when the daemon that kept this wait is gone, as while it is replaced.
    let mut gone: Option<Instant> = None;
    loop {
        let returning = gone.is_some_and(|since| since.elapsed() < RESTART);
        match wait_once(until) {
            Answer::Said(200, answer) if answer["timed_out"] == true => return TIMED_OUT,
            Answer::Said(200, answer) => return print_messages(&answer),
            Answer::Lost => gone = Some(Instant::now()),
            Answer::Said(503, _) | Answer::Absent if returning => {}
            Answer::Said(_, answer) => {
                say(text(&answer["error"]).unwrap_or("the daemon refused"));
                return FAILED;
            }
            Answer::Absent => {
                say(SILENT_DAEMON);
                return FAILED;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub fn help(manage: &str) {
    let thread = std::env::var("CODEX_THREAD_ID")
        .ok()
        .filter(|t| t.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'));
    let thread = thread.map_or(String::new(), |t| format!("&codex_thread={t}"));
    let me = ask(
        &format!("/api/team/me?pid={}{thread}", std::process::id()),
        HELP_PATIENCE_MS,
    );
    let (who, address) = identity(me.as_ref());
    let start = address.map_or(String::new(), |address| super::help::starting(&address));
    println!("Collaborate with agents across machines.\n{who}\n{start}{COLLABORATION}\n\nManaging Overlord\n{manage}");
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
