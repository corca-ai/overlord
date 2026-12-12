//! Muse returns no account ID. Bind both allowance windows to the same local
//! profile before and after the read, using only a digest in the cache.
use super::{Env, new_account, window};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn profile(home: &Path) -> Option<String> {
    let path = home.join(".config/muse/auth.json");
    let mut text = String::new();
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    file.take(1_048_577).read_to_string(&mut text).ok()?;
    if text.len() > 1_048_576 || !serde_json::from_str::<Value>(&text).ok()?.is_object() {
        return None;
    }
    Some(text)
}

fn usage(env: &Env) -> Option<Value> {
    let program = env.executable("muse").filter(|p| p.is_absolute())?;
    let child = Command::new(program)
        .args(["usage", "--json"])
        .current_dir(&env.home)
        .env_clear()
        .env("HOME", &env.home)
        .env("PATH", &env.path_env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    read_usage(child)
}

fn read_usage(mut child: std::process::Child) -> Option<Value> {
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if stdout.take(65537).read_to_end(&mut buf).is_ok() && buf.len() <= 65536 {
            let _ = tx.send(buf);
        }
    });
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if let Ok(Some(status)) = child.try_wait() {
            let bytes = rx.recv_timeout(until.saturating_duration_since(Instant::now())).ok()?;
            return status.success().then(|| serde_json::from_slice(&bytes).ok()).flatten();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

fn windows(allowance: &Value) -> Option<(u64, Value)> {
    let at = allowance["asOfMs"].as_u64().filter(|n| *n > 0)?;
    let read = |key: &str| {
        let used = allowance[key]["usedPercent"]
            .as_f64()
            .filter(|n| (0.0..=100.0).contains(n))?;
        let reset = allowance[key]["resetsAtMs"].as_u64().filter(|n| *n > at)?;
        window(key, Some(used), &json!(reset / 1000))
    };
    Some((at, json!([read("window")?, read("weekly")?])))
}

pub(super) fn collect(env: &Env) -> Option<Value> {
    if !crate::ext::is_enabled("muse-quota") {
        return None;
    }
    let before = profile(&env.home)?;
    let mut out = new_account("muse", &before, env.now_ms);
    if let Some(raw) = usage(env)
        && profile(&env.home).as_ref() == Some(&before)
        && let Some((at, both)) = windows(&raw["allowance"])
    {
        out["updated_at"] = json!(at);
        out["windows"] = both;
    } else {
        out["error"] = json!("usage unavailable");
    }
    Some(out)
}

#[test]
fn require_both_windows_and_preserve_exhaustion() {
    let mut sample = json!({"asOfMs":5000,"window":{"usedPercent":10,"resetsAtMs":8000}});
    assert!(windows(&sample).is_none());
    sample["weekly"] = json!({"usedPercent":100,"resetsAtMs":14000});
    let (at, both) = windows(&sample).unwrap();
    assert_eq!(at, 5000);
    assert_eq!(both[1]["remaining"], 0.0);
    assert_eq!(both[1]["resets_at"], 14);
    sample["weekly"]["usedPercent"] = json!(-1);
    assert!(windows(&sample).is_none());
}
