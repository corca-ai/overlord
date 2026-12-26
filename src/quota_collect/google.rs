use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Env, load_json, new_account, window};

/// `prefix` names the models of a group after the first, whose buckets have the same names.
fn google_bucket_window(group: &Value, prefix: &str, item: &Value) -> Option<Value> {
    let remaining = item["remaining_fraction"]
        .as_f64()
        .or_else(|| item["remainingFraction"].as_f64())
        .filter(|r| r.is_finite())?;
    let raw_label = item["display_name"]
        .as_str()
        .or_else(|| item["name"].as_str())
        .or_else(|| group["name"].as_str())
        .unwrap_or("quota");
    let label = match raw_label {
        "Weekly Limit Remaining" => "7d",
        "Five Hour Limit Remaining" => "5h",
        other => other,
    };
    let reset = if !item["reset_time"].is_null() {
        &item["reset_time"]
    } else {
        &item["resetTime"]
    };
    window(&format!("{prefix}{label}"), Some(100.0 * (1.0 - remaining)), reset)
}

pub(super) fn parse_google_payload(out: &mut Value, value: &Value) {
    let groups_val = &value["command"]["data"]["groups"];
    let groups: Vec<&Value> = if let Some(arr) = groups_val.as_array() {
        arr.iter().collect()
    } else if groups_val.is_object() {
        vec![groups_val]
    } else {
        Vec::new()
    };
    let mut windows = Vec::new();
    for (i, group) in groups.into_iter().enumerate() {
        let name = group["name"]
            .as_str()
            .or_else(|| group["display_name"].as_str())
            .unwrap_or("");
        let name = name.trim_end_matches(" models").trim_end_matches(" Models");
        let prefix = if i > 0 && !name.is_empty() {
            format!("{name} ")
        } else {
            String::new()
        };
        for item in group["buckets"].as_array().into_iter().flatten() {
            if let Some(w) = google_bucket_window(group, &prefix, item) {
                windows.push(w);
            }
        }
    }
    out["windows"] = Value::Array(windows);
    if out["windows"].as_array().is_none_or(Vec::is_empty) {
        out["error"] = json!("usage unavailable");
    }
}

fn google_failure_message(output: &Output) -> &'static str {
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .to_ascii_lowercase();
    if combined.contains("sign in") {
        "login required"
    } else {
        "usage unavailable"
    }
}

pub(super) fn google(env: &Env) -> Option<Value> {
    let config = load_json(&env.home.join(".gemini/google_accounts.json"));
    let active = config["active"].as_str().filter(|s| !s.is_empty())?;
    let mut out = new_account("google", active, env.now_ms);
    let Some(bin) = env.executable("agy") else {
        out["error"] = json!("usage unavailable");
        return Some(out);
    };
    let mut cmd = Command::new(bin);
    cmd.args(["usage", "--json"])
        .current_dir(&env.home)
        .env("PATH", &env.path_env)
        .stdin(Stdio::null());
    let Ok(output) = crate::daemon::output_within(&mut cmd, Duration::from_secs(25)) else {
        out["error"] = json!("usage unavailable");
        return Some(out);
    };
    if !output.status.success() {
        out["error"] = json!(google_failure_message(&output));
        return Some(out);
    }
    match serde_json::from_slice::<Value>(&output.stdout) {
        Ok(v) if v.is_object() => parse_google_payload(&mut out, &v),
        _ => out["error"] = json!("usage unavailable"),
    }
    Some(out)
}
