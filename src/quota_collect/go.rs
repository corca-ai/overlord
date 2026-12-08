use serde_json::{Value, json};

use super::transport::curl_json;
use super::{Env, load_json, new_account, window};

pub(super) fn go(env: &Env) -> Option<Value> {
    let pi_go = load_json(&env.pi_home.join("auth.json"));
    let oc_go = load_json(&env.home.join(".local/share/opencode/auth.json"));
    let token = pi_go["opencode-go"]["key"]
        .as_str()
        .or_else(|| oc_go["opencode-go"]["key"].as_str())
        .filter(|s| !s.is_empty())?;
    let mut out = new_account("go", token, env.now_ms);
    let Ok(resp) = curl_json("https://opencode.ai/inference/go/v1/usage", token, &[]) else {
        out["error"] = json!("usage unavailable");
        return Some(out);
    };
    let usage = &resp["usage"];
    let mut windows = Vec::new();
    for (key, label) in [("rolling", "5h"), ("weekly", "7d"), ("monthly", "month")] {
        let item = &usage[key];
        if item.is_object() {
            if let Some(w) = window(label, item["percent"].as_f64(), &item["resetsAt"]) {
                windows.push(w);
            }
        }
    }
    out["windows"] = Value::Array(windows);
    if out["windows"].as_array().is_none_or(Vec::is_empty) {
        out["error"] = json!("usage unavailable");
    }
    Some(out)
}
