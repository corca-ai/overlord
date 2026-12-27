//! What `overlord list` prints: the machines, who works there, and what the accounts have left.
//! It is meant for an agent that has to decide where and by whom work is done.

use std::collections::BTreeMap;

use serde_json::Value;

const DAY_MS: f64 = 86_400_000.0;
/// A reading this old says little about now.
const STALE_MS: u64 = 30 * 60_000;

pub(super) fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.is_empty())
}

/// One agent as address, kind, project and state, and what stands in the way of its address.
fn row(host: &str, agent: &Value) -> Vec<String> {
    let address = text(&agent["name"]).map_or("—".into(), |name| format!("{name}@{host}"));
    let pane = agent["pane"].as_str().unwrap_or("?");
    let remark = match (text(&agent["problem"]), agent["duplicate"] == true, address == "—") {
        (Some(problem), ..) => format!("({problem}: {pane})"),
        (_, true, _) => format!("(duplicate name: {pane})"),
        (_, _, true) => format!("(no address: {pane})"),
        _ => String::new(),
    };
    let or = |v: &Value, other: &str| text(v).unwrap_or(other).to_string();
    let kind = or(&agent["agent"], "agent");
    vec![
        address,
        kind,
        or(&agent["project"], "—"),
        or(&agent["state"], "unknown"),
        remark,
    ]
}

/// Lines up all columns but the last.
fn table(rows: &[Vec<String>]) -> Vec<String> {
    let width = |column: usize| {
        let cells = rows.iter().filter_map(|r| r.get(column));
        cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
    };
    let line = |r: &Vec<String>| {
        let last = r.len().saturating_sub(1);
        let pad = |(i, cell): (usize, &String)| match i {
            i if i == last => cell.clone(),
            i => format!("{cell:<w$}  ", w = width(i)),
        };
        let cells: String = r.iter().enumerate().map(pad).collect();
        format!("  {}", cells.trim_end())
    };
    rows.iter().map(line).collect()
}

fn disk_size(bytes: f64) -> String {
    match (bytes / 1e9).round() {
        gb if gb < 1000.0 => format!("{gb} GB"),
        gb => format!("{:.1} TB", gb / 1000.0),
    }
}

/// What is free of a machine; nothing from one whose Overlord does not tell yet.
fn capacity(c: &Value) -> Option<String> {
    let system = match (c["os"].as_str()?, c["arch"].as_str()?) {
        ("macos", "aarch64") => "macOS arm64".into(),
        ("macos", arch) => format!("macOS {arch}"),
        (os, arch) => format!("{os} {arch}"),
    };
    let mut parts = vec![system];
    if let Some(cores) = c["cores"].as_u64() {
        let busy = c["cpu"]
            .as_f64()
            .map_or("load unknown".into(), |cpu| format!("{cpu:.0}% busy"));
        parts.push(format!("{cores} cores {busy}"));
    }
    if let (Some(used), Some(total)) = (c["mem"].as_f64(), c["mem_total"].as_f64().filter(|t| *t > 0.0)) {
        let gib = f64::from(1 << 30);
        let free = total * (1.0 - used / 100.0) / gib;
        parts.push(format!("memory {free:.0} of {:.0} GB free", total / gib));
    }
    if let Some(free) = c["disk"]["available"].as_f64() {
        parts.push(format!("disk {} free", disk_size(free)));
    }
    Some(parts.join(", "))
}

fn period_ms(label: &str) -> Option<f64> {
    match label.rsplit(' ').next()? {
        "5h" => Some(5.0 / 24.0 * DAY_MS),
        "7d" => Some(7.0 * DAY_MS),
        "month" => Some(365.25 / 12.0 * DAY_MS),
        _ => None,
    }
}

fn span(ms: f64) -> String {
    let hours = ms / 3_600_000.0;
    match hours {
        h if h < 2.0 => format!("{:.0}m", (h * 60.0).ceil()),
        h if h < 48.0 => format!("{h:.0}h"),
        h => format!("{:.1}d", h / 24.0),
    }
}

/// The same limits as the colours of the dashboard: what is left against the time that is left.
fn pace(remaining: f64, left: f64) -> &'static str {
    match remaining / left.max(0.1) {
        _ if remaining <= 0.0 => "used up",
        ratio if ratio < 0.8 => "too fast",
        ratio if ratio > 1.25 => "plenty left",
        _ => "on pace",
    }
}

/// One allowance: how much is used, against how much of its period is gone.
fn allowance(window: &Value, now: u64) -> Option<Vec<String>> {
    let (label, remaining) = (window["label"].as_str()?, window["remaining"].as_f64()?);
    let used = format!("{:.0}% used", 100.0 - remaining);
    let Some(reset) = window["resets_at"].as_f64().map(|s| s * 1000.0) else {
        return Some(vec![label.into(), used, "reset unknown".into()]);
    };
    let wait = reset - now as f64;
    if wait <= 0.0 {
        return None;
    }
    let mut cells = vec![label.into(), used];
    if let Some(period) = period_ms(label) {
        let left = (wait / period * 100.0).min(100.0);
        cells.push(format!("{:.0}% of time gone", 100.0 - left));
        cells.push(format!("resets in {}", span(wait)));
        cells.push(pace(remaining, left).into());
    } else {
        cells.push(format!("resets in {}", span(wait)));
    }
    Some(cells)
}

fn provider(account: &Value) -> &str {
    match account["provider"].as_str() {
        Some("google") => "antigravity",
        Some(name) => name,
        None => "?",
    }
}

struct Account<'a> {
    hosts: Vec<&'a str>,
    latest: &'a Value,
}

/// Every account once, with the machines that are logged in to it, as last read by any of them.
fn accounts(answer: &Value) -> BTreeMap<(&str, &str), Account<'_>> {
    let mut found = BTreeMap::new();
    for host in answer["hosts"].as_array().into_iter().flatten() {
        let name = host["host"].as_str().unwrap_or("?");
        for account in host["accounts"].as_array().into_iter().flatten() {
            let key = (provider(account), account["id"].as_str().unwrap_or("?"));
            let known = found.entry(key).or_insert(Account {
                hosts: Vec::new(),
                latest: account,
            });
            known.hosts.push(name);
            if account["updated_at"].as_u64() > known.latest["updated_at"].as_u64() {
                known.latest = account;
            }
        }
    }
    found
}

fn account_lines((provider, _): (&str, &str), account: &Account, now: u64) -> Vec<String> {
    let windows = account.latest["windows"].as_array().into_iter().flatten();
    let rows: Vec<_> = windows.filter_map(|w| allowance(w, now)).collect();
    let mut head = format!("{provider} on {}", account.hosts.join(", "));
    let age = now.saturating_sub(account.latest["updated_at"].as_u64().unwrap_or(0));
    if let Some(error) = text(&account.latest["error"]) {
        head += &format!(" ({error})");
    } else if rows.is_empty() {
        head += " (not known yet)";
    } else if age > STALE_MS {
        head += &format!(" (as of {} ago)", span(age as f64));
    }
    std::iter::once(head).chain(table(&rows)).collect()
}

/// What `list` prints, and the hosts it knows nothing of.
pub(super) fn listing(answer: &Value, now: u64) -> (String, Vec<&str>) {
    let (mut lines, mut silent) = (Vec::new(), Vec::new());
    for host in answer["hosts"].as_array().into_iter().flatten() {
        let name = host["host"].as_str().unwrap_or("?");
        let Some(agents) = host["agents"].as_array() else {
            silent.push(name);
            continue;
        };
        let free = capacity(&host["capacity"]).map_or(String::new(), |c| format!(": {c}"));
        lines.push(format!("{name}{free}"));
        if agents.is_empty() {
            lines.push("  no agents".into());
        }
        lines.extend(table(&agents.iter().map(|a| row(name, a)).collect::<Vec<_>>()));
        lines.push(String::new());
    }
    let accounts = accounts(answer);
    if !accounts.is_empty() {
        lines.push("ACCOUNTS".into());
        lines.extend(accounts.iter().flat_map(|(key, a)| account_lines(*key, a, now)));
    }
    let printed = lines.join("\n").trim_end().to_string();
    (if printed.is_empty() { printed } else { printed + "\n" }, silent)
}

#[cfg(test)]
#[path = "listing_tests.rs"]
mod tests;
