use serde_json::{Value, json};

use super::transport::curl_json;
use super::{Env, load_json, new_account, window};

pub(super) fn go(env: &Env) -> Vec<Value> {
    let pi_go = load_json(&env.pi_home.join("auth.json"));
    let oc_go = load_json(&env.home.join(".local/share/opencode/auth.json"));
    let pi = pi_go["opencode-go"]["key"].as_str();
    let oc = oc_go["opencode-go"]["key"].as_str();
    distinct_accounts(pi, oc, |token| account(env, token))
}

fn distinct_accounts(pi: Option<&str>, oc: Option<&str>, fetch: impl Fn(&str) -> Value + Sync) -> Vec<Value> {
    let pi = pi.filter(|s| !s.trim().is_empty());
    let oc = oc.filter(|s| !s.trim().is_empty() && Some(*s) != pi);
    match (pi, oc) {
        (Some(a), Some(b)) => std::thread::scope(|scope| {
            let other = scope.spawn(|| fetch(b));
            let mut accounts = vec![fetch(a)];
            accounts.extend(other.join().ok());
            accounts
        }),
        (a, b) => a.or(b).map(fetch).into_iter().collect(),
    }
}

fn account(env: &Env, token: &str) -> Value {
    let mut out = new_account("go", token, env.now_ms);
    let Ok(resp) = curl_json("https://opencode.ai/inference/go/v1/usage", token, &[]) else {
        out["error"] = json!("usage unavailable");
        return out;
    };
    let usage = &resp["usage"];
    let mut windows = Vec::new();
    for (key, label) in [("rolling", "5h"), ("weekly", "7d"), ("monthly", "month")] {
        let item = &usage[key];
        if item.is_object()
            && let Some(w) = window(label, item["percent"].as_f64(), &item["resetsAt"])
        {
            windows.push(w);
        }
    }
    out["windows"] = Value::Array(windows);
    if out["windows"].as_array().is_none_or(Vec::is_empty) {
        out["error"] = json!("usage unavailable");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn each_distinct_go_profile_is_queried_once() {
        let calls = AtomicUsize::new(0);
        let collect = |pi, oc| {
            calls.store(0, Ordering::Relaxed);
            let accounts = distinct_accounts(pi, oc, |key| {
                calls.fetch_add(1, Ordering::Relaxed);
                json!(key)
            });
            assert_eq!(calls.load(Ordering::Relaxed), accounts.len());
            Value::Array(accounts)
        };
        let (a, b) = (Some("pi"), Some("oc"));
        assert_eq!(collect(a, b), json!(["pi", "oc"]));
        assert_eq!(collect(a, a), json!(["pi"]));
        assert_eq!(collect(a, None), json!(["pi"]));
        assert_eq!(collect(None, b), json!(["oc"]));
        assert_eq!(collect(Some(" "), b), json!(["oc"]));
        assert_eq!(collect(None, Some("")), json!([]));
    }
}
