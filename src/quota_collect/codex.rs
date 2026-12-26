use serde_json::{Value, json};

use super::transport::{RpcStep, rpc};
use super::{Env, epoch, load_json, new_account, window};

fn codex_bucket_windows(key: &str, bucket: &Value, windows: &mut Vec<Value>) {
    if !bucket.is_object() {
        return;
    }
    for name in ["primary", "secondary"] {
        let item = &bucket[name];
        if !item.is_object() {
            continue;
        }
        let base = match item["windowDurationMins"].as_u64() {
            Some(300) => "5h".to_string(),
            Some(10080) => "7d".to_string(),
            Some(m) if m > 0 => format!("{m}m"),
            _ => name.to_string(),
        };
        let label = if key != "codex" {
            format!("{} {base}", bucket["limitName"].as_str().unwrap_or(key))
        } else {
            base
        };
        if let Some(w) = window(&label, item["usedPercent"].as_f64(), &item["resetsAt"]) {
            windows.push(w);
        }
    }
}

fn parse_codex_credits(out: &mut Value, credits: &Value) {
    if !credits.is_object() {
        return;
    }
    if let Some(count) = credits["availableCount"].as_u64().filter(|n| *n <= 1000) {
        out["banked"] = json!(count);
    }
    let mut expiries: Vec<Option<u64>> = credits["credits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["status"].as_str() == Some("available"))
        .map(|c| epoch(&c["expiresAt"]))
        .collect();
    expiries.sort_by_key(|v| (v.is_none(), v.unwrap_or(0)));
    let earliest = expiries.iter().flatten().copied().min();
    out["banked_expiries"] = json!(expiries);
    out["banked_expires_at"] = json!(earliest);
}

pub(super) fn parse_codex_result(out: &mut Value, value: &Value) {
    let mut windows = Vec::new();
    // Preserve deterministic iteration order when rateLimitsByLimitId is a map.
    if let Some(map) = value["rateLimitsByLimitId"].as_object() {
        for (key, bucket) in map {
            codex_bucket_windows(key, bucket, &mut windows);
        }
    } else if !value["rateLimits"].is_null() {
        codex_bucket_windows("codex", &value["rateLimits"], &mut windows);
    }
    out["windows"] = Value::Array(windows);
    parse_codex_credits(out, &value["rateLimitResetCredits"]);
    if out["windows"].as_array().is_none_or(Vec::is_empty) {
        out["error"] = json!("usage unavailable");
    }
}

pub(super) fn codex(env: &Env) -> Option<Value> {
    let auth = load_json(&env.codex_home.join("auth.json"));
    let key = auth["tokens"]["account_id"]
        .as_str()
        .or_else(|| auth["account_id"].as_str())
        .filter(|s| !s.is_empty())?;
    let mut out = new_account("codex", key, env.now_ms);
    let Some(bin) = env.executable("codex") else {
        out["error"] = json!("usage unavailable");
        return Some(out);
    };
    let reqs: [RpcStep; 3] = [
        (
            json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "overlord_quota", "version": "0.1"}, "capabilities": {"experimentalApi": true}}}),
            Some(|v: &Value| v["id"].as_i64() == Some(1)),
        ),
        (json!({"method": "initialized"}), None),
        (
            json!({"id": 2, "method": "account/rateLimits/read"}),
            Some(|v: &Value| v["id"].as_i64() == Some(2)),
        ),
    ];
    match rpc(env, &bin, &["app-server"], &reqs) {
        Ok(resp) if resp["result"].is_object() => parse_codex_result(&mut out, &resp["result"]),
        _ => out["error"] = json!("usage unavailable"),
    }
    Some(out)
}
