use super::claude::claude_with;
use super::codex::parse_codex_result;
use super::google::parse_google_payload;
use super::*;

#[test]
fn sha256_and_identity_match_standard_vectors() {
    // NIST SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
    assert_eq!(identity("codex", "abc"), "codex:ba7816bf8f01cfea4141");
}

#[test]
fn epoch_parses_iso_fractional_seconds_offsets_and_rejects_bool() {
    assert_eq!(epoch(&json!(true)), None);
    assert_eq!(epoch(&json!(1800000000)), Some(1800000000));
    assert_eq!(
        epoch(&json!("2026-12-05T12:00:00.5z")),
        epoch(&json!("2026-12-05T12:00:00.500000+00:00"))
    );
    assert_eq!(
        epoch(&json!("2026-12-05T12:00:00.123456789Z")),
        epoch(&json!("2026-12-05T12:00:00Z"))
    );
    assert_eq!(
        epoch(&json!("2026-12-05T21:00:00+09:00")),
        epoch(&json!("2026-12-05T12:00:00Z"))
    );
    assert_eq!(epoch(&json!("2026-12-05T12:00:00+한a")), None);
    assert_eq!(epoch(&json!("2026-12-05T12:00:00++9:+0")), None);
    assert_eq!(window("5h", None, &Value::Null), None);
}

#[test]
fn codex_normalizes_and_redacts_credentials() {
    let mut codex_out = new_account("codex", "account-private", 1000);
    let result = json!({
        "rateLimitsByLimitId": {
            "codex": { "primary": { "usedPercent": 91, "windowDurationMins": 10080, "resetsAt": 1800000000 } }
        },
        "rateLimitResetCredits": {
            "availableCount": 2,
            "credits": [
                { "status": "available", "expiresAt": 1800000020 },
                { "status": "available", "expiresAt": 1800000010 },
            ]
        }
    });
    parse_codex_result(&mut codex_out, &result);
    assert_eq!(
        codex_out["windows"],
        json!([{"label": "7d", "remaining": 9.0, "resets_at": 1800000000}])
    );
    assert_eq!(codex_out["banked"], json!(2));
    assert_eq!(codex_out["banked_expires_at"], json!(1800000010));
    assert_eq!(codex_out["banked_expiries"], json!([1800000010, 1800000020]));
    assert!(!codex_out.to_string().contains("account-private"));
}

#[test]
fn google_normalizes_and_redacts_credentials() {
    let mut google_out = new_account("google", "private@example.com", 1000);
    let payload = json!({
        "command": {
            "data": {
                "groups": {
                    "buckets": [{
                        "display_name": "Weekly Limit Remaining",
                        "remaining_fraction": 0.98,
                        "reset_time": 1800000000,
                    }]
                }
            }
        }
    });
    parse_google_payload(&mut google_out, &payload);
    assert_eq!(google_out["windows"][0]["label"], "7d");
    assert_eq!(google_out["windows"][0]["remaining"].as_f64().unwrap().round(), 98.0);
    assert!(!google_out.to_string().contains("private@example.com"));
}

#[test]
fn the_quotas_of_two_groups_of_models_can_be_told_apart() {
    let bucket = |name: &str, left: f64| json!({"display_name": name, "remaining_fraction": left, "reset_time": null});
    let group = |name: &str, left: f64| {
        let buckets = [
            bucket("Weekly Limit Remaining", left),
            bucket("Five Hour Limit Remaining", 1.0),
        ];
        json!({"name": name, "buckets": buckets})
    };
    let groups = [group("Gemini Models", 0.9), group("Claude and GPT models", 0.4)];
    let mut out = new_account("google", "someone", 1000);
    parse_google_payload(&mut out, &json!({"command": {"data": {"groups": groups}}}));
    let labels: Vec<_> = out["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["7d", "5h", "Claude and GPT 7d", "Claude and GPT 5h"]);
}

fn setup_expired_claude_fixture(dir: &Path, now_ms: u64) -> Env {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join(".overlord")).unwrap();
    std::fs::create_dir_all(dir.join(".pi/agent")).unwrap();
    let claude = json!({"oauthAccount": {"accountUuid": "acct-1"}});
    let captured = json!({
        "account_id": "acct-1",
        "updated_at": 1000,
        "rate_limits": { "five_hour": { "used_percentage": 90, "resets_at": 1 } }
    });
    let pi = json!({"anthropic": {"access": "tok"}});
    std::fs::write(dir.join(".claude.json"), claude.to_string()).unwrap();
    std::fs::write(dir.join(".overlord/claude-quotas.json"), captured.to_string()).unwrap();
    std::fs::write(dir.join(".pi/agent/auth.json"), pi.to_string()).unwrap();
    Env {
        home: dir.to_path_buf(),
        pi_home: dir.join(".pi/agent"),
        codex_home: dir.join(".codex"),
        claude_config_dir: None,
        path_env: String::new(),
        now_ms,
    }
}

#[test]
fn expired_claude_capture_falls_back_to_live_oauth() {
    let dir = std::env::temp_dir().join(format!("overlord-quota-collect-{}", std::process::id()));
    let now_ms = 1_700_000_000_000u64;
    let env = setup_expired_claude_fixture(&dir, now_ms);
    let live_usage = json!({ "five_hour": { "utilization": 15, "resets_at": now_ms / 1000 + 3600 } });
    let acct = claude_with(
        &env,
        |_| None,
        |tok| {
            assert_eq!(tok, "tok");
            Some(live_usage.clone())
        },
    )
    .unwrap();
    assert_eq!(acct["windows"].as_array().unwrap().len(), 1);
    assert_eq!(acct["windows"][0]["remaining"], 85.0);
    assert!(acct["error"].is_null());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_large_settings_file_is_still_read() {
    let path = crate::state_file("large.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        json!({"history": "x".repeat(3 << 20), "account": "me"}).to_string(),
    )
    .unwrap();
    assert_eq!(super::load_json(&path)["account"], "me");
}

#[test]
fn an_old_claude_capture_only_stands_in_for_a_live_answer() {
    let dir = crate::state_file("old-capture");
    let now_ms = 1_700_000_000_000u64;
    let env = setup_expired_claude_fixture(&dir, now_ms);
    let week = now_ms / 1000 + 86_400;
    let capture = |at: u64| {
        let limits = json!({ "seven_day": { "used_percentage": 5, "resets_at": week } });
        let captured = json!({ "account_id": "acct-1", "updated_at": at, "rate_limits": limits });
        std::fs::write(dir.join(".overlord/claude-quotas.json"), captured.to_string()).unwrap();
    };
    let live = json!({ "seven_day": { "utilization": 95, "resets_at": week } });
    let left = |live: Option<Value>| {
        let account = claude_with(&env, |_| None, |_| live).unwrap();
        (
            account["windows"][0]["remaining"].as_f64().unwrap(),
            account["updated_at"].clone(),
        )
    };
    capture(now_ms - 86_400_000);
    assert_eq!(left(Some(live.clone())).0, 5.0);
    assert_eq!(left(None), (95.0, json!(now_ms - 86_400_000)));
    capture(now_ms - 60_000);
    assert_eq!(left(Some(live)).0, 95.0, "told a moment ago");
}
