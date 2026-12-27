use super::*;
use std::os::unix::fs::PermissionsExt;

/// Puts an extension on disk, its program included, without installing it.
fn source(id: &str, manifest: Value, program: &str) -> PathBuf {
    let dir = crate::state_file("sources").join(id);
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    let mut full = json!({"api_version": 1, "id": id, "command": "./run"});
    full.as_object_mut()
        .unwrap()
        .extend(manifest.as_object().unwrap().clone());
    std::fs::write(dir.join("extension.json"), full.to_string()).unwrap();
    std::fs::write(dir.join("run"), format!("#!/bin/sh\n{program}\n")).unwrap();
    std::fs::set_permissions(dir.join("run"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.join("ui/index.html"), "<p>ui</p>").unwrap();
    dir
}

fn ext(args: &[&str]) -> Result<(), String> {
    cli::run(&args.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn install(id: &str, manifest: Value, program: &str) {
    ext(&["add", source(id, manifest, program).to_str().unwrap()]).unwrap();
    ext(&["enable", id]).unwrap();
    reload();
}

fn listed(id: &str) -> Value {
    let all = capabilities()["extensions"].as_array().unwrap().clone();
    all.into_iter().find(|e| e["id"] == id).unwrap_or(Value::Null)
}

#[test]
fn an_extension_is_added_disabled_then_enabled_then_gone() {
    let dir = source("meter", json!({"kind": "quota"}), "echo '{}'");
    ext(&["add", dir.to_str().unwrap()]).unwrap();
    reload();
    assert_eq!(
        (listed("meter")["enabled"].as_bool(), is_enabled("meter")),
        (Some(false), false)
    );
    assert!(
        ext(&["add", dir.to_str().unwrap()])
            .unwrap_err()
            .contains("already exists")
    );
    ext(&["check", "meter"]).unwrap();
    ext(&["list"]).unwrap();
    ext(&["enable", "meter"]).unwrap();
    reload();
    assert!(is_enabled("meter"));
    ext(&["disable", "meter"]).unwrap();
    reload();
    assert!(!is_enabled("meter"));
    ext(&["remove", "meter"]).unwrap();
    reload();
    assert_eq!(listed("meter"), Value::Null);
}

#[test]
fn an_extension_is_added_disabled_though_an_earlier_one_of_its_name_was_enabled() {
    install("meter", json!({"kind": "quota"}), "echo '{}'");
    std::fs::remove_dir_all(extensions_dir().join("meter")).unwrap();
    ext(&[
        "add",
        source("meter", json!({"kind": "quota"}), "echo '{}'").to_str().unwrap(),
    ])
    .unwrap();
    reload();
    assert!(!is_enabled("meter"));
}

#[test]
fn a_removal_that_failed_can_be_repeated() {
    install("meter", json!({"kind": "quota"}), "echo '{}'");
    let config = std::fs::read(extensions_config_path()).unwrap();
    std::fs::write(extensions_config_path(), "{damaged").unwrap();
    assert!(ext(&["remove", "meter"]).unwrap_err().contains("damaged"));
    std::fs::write(extensions_config_path(), config).unwrap();
    ext(&["remove", "meter"]).unwrap();
    assert!(!extensions_dir().join("meter").exists());
}

#[test]
fn an_extension_that_cannot_work_is_not_added() {
    let taken = source("claude", json!({"kind": "quota"}), "");
    assert!(ext(&["add", taken.to_str().unwrap()]).unwrap_err().contains("built-in"));
    let missing = source("lost", json!({"kind": "quota", "command": "./none"}), "");
    assert!(
        ext(&["add", missing.to_str().unwrap()])
            .unwrap_err()
            .contains("not executable")
    );
    let escape = json!({"kind": "previewer", "entry": "ui/none.html", "globs": ["*.x"]});
    let escape = source("escape", escape, "");
    assert!(
        ext(&["add", escape.to_str().unwrap()])
            .unwrap_err()
            .contains("not found")
    );
    let left: Vec<_> = std::fs::read_dir(extensions_dir()).unwrap().collect();
    assert!(left.is_empty(), "nothing half-installed stays: {left:?}");
    for args in [
        &["check", "../x"][..],
        &["remove", "../x"],
        &["enable", "../x"],
        &["remove", "none"],
        &["add"],
        &[],
    ] {
        assert!(ext(args).is_err(), "{args:?}");
    }
}

#[test]
fn an_extension_whose_program_is_missing_cannot_be_enabled() {
    let needs = json!({"kind": "quota", "requires": ["no-such-program-anywhere"]});
    ext(&["add", source("needy", needs, "").to_str().unwrap()]).unwrap();
    assert!(
        ext(&["enable", "needy"])
            .unwrap_err()
            .contains("no-such-program-anywhere")
    );
    reload();
    let refused = update_extension("needy", Some(true), BTreeMap::new(), BTreeMap::new());
    assert!(refused.unwrap_err().contains("missing dependencies"));
}

#[test]
fn a_built_in_adapter_can_be_switched_off() {
    assert!(is_enabled("codex"));
    update_extension("codex", Some(false), BTreeMap::new(), BTreeMap::new()).unwrap();
    assert!(!is_enabled("codex") && is_enabled("claude"));
    let field = BTreeMap::from([("a".to_string(), json!(1))]);
    assert!(update_extension("codex", None, field, BTreeMap::new()).is_err());
    assert!(update_extension("none", Some(true), BTreeMap::new(), BTreeMap::new()).is_err());
}

fn configured() -> Value {
    let field = |kind: &str, secret: bool| json!({"type": kind, "secret": secret});
    json!({"kind": "quota", "config": {"limit": field("number", false), "token": field("string", true)}})
}

#[test]
fn a_secret_reaches_the_program_but_never_the_browser() {
    let program = r#"in=$(cat); case "$in" in *hunter2*) echo "$in" >&2; echo '{"id":"ok","provider":"go","windows":[],"updated_at":1}';; *) echo '[]';; esac"#;
    install("meter", configured(), program);
    assert_eq!(collect_external_quotas(), Vec::<Value>::new());
    assert!(
        listed("meter")["last_error"]
            .as_str()
            .unwrap()
            .contains("invalid quota account")
    );
    let secret = BTreeMap::from([("token".to_string(), "hunter2".to_string())]);
    let limit = BTreeMap::from([("limit".to_string(), json!(5))]);
    let shown = update_extension("meter", None, limit, secret).unwrap();
    assert!(!shown.to_string().contains("hunter2"), "{shown}");
    assert_eq!(collect_external_quotas()[0]["id"], "ok");
    assert_eq!(listed("meter")["last_error"], Value::Null);
    let mode = std::fs::metadata(secrets_path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "only its owner reads the file");
}

#[test]
fn a_program_that_fails_does_not_tell_its_secret() {
    install("meter", configured(), "echo 'bad token hunter2' >&2; exit 3");
    let secret = BTreeMap::from([("token".to_string(), "hunter2".to_string())]);
    update_extension("meter", None, BTreeMap::new(), secret).unwrap();
    collect_external_quotas();
    let error = listed("meter")["last_error"].to_string();
    assert!(error.contains("[REDACTED]") && !error.contains("hunter2"), "{error}");
}

#[test]
fn a_setting_is_taken_back_with_null() {
    install("meter", configured(), "echo '{}'");
    let set = |value: Value| {
        let limit = BTreeMap::from([("limit".to_string(), value)]);
        update_extension("meter", None, limit, BTreeMap::new()).unwrap();
        let known = super::capabilities();
        let all = known["extensions"].as_array().unwrap();
        let meter = all.iter().find(|ext| ext["id"] == "meter").unwrap();
        meter["config"]["limit"]["value"].clone()
    };
    assert_eq!(set(json!(5)), json!(5));
    assert_eq!(set(Value::Null), Value::Null);
}

#[test]
fn settings_of_the_wrong_kind_are_refused() {
    install("meter", configured(), "echo '{}'");
    let try_value = |key: &str, value: Value| {
        update_extension("meter", None, BTreeMap::from([(key.into(), value)]), BTreeMap::new()).unwrap_err()
    };
    assert!(try_value("limit", json!("five")).contains("wrong value type"));
    assert!(try_value("token", json!("hunter2")).contains("is secret"));
    assert!(try_value("other", json!(1)).contains("unknown"));
    let plain = BTreeMap::from([("limit".to_string(), "5".to_string())]);
    assert!(
        update_extension("meter", None, BTreeMap::new(), plain)
            .unwrap_err()
            .contains("not declared secret")
    );
}

#[test]
fn a_notifier_is_told_what_happened() {
    assert!(!has_external_notifiers());
    install("bell", json!({"kind": "notifier"}), "cat > told; echo '{}'");
    assert!(has_external_notifiers());
    let text = |s: &str| s.to_string();
    notify_external(&StateTransition {
        host: text("mac"),
        pane: text("%1"),
        agent: text("claude"),
        cwd: text("/repo"),
        from: text("working"),
        to: text("idle"),
        message: Some(text("done")),
        timestamp: 7,
    });
    let told = std::fs::read_to_string(extensions_dir().join("bell/told")).unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(
        (told["event"].as_str(), told["pane"].as_str()),
        (Some("idle"), Some("%1"))
    );
}

#[test]
fn a_previewer_serves_its_own_files_only() {
    let manifest = json!({"kind": "previewer", "entry": "ui/index.html", "globs": ["*.x"]});
    install("viewer", manifest, "");
    let root = extensions_dir().join("viewer");
    std::fs::write(root.join(".hidden"), "").unwrap();
    std::os::unix::fs::symlink("/etc/hosts", root.join("ui/way-out")).unwrap();
    assert_eq!(
        resolve_previewer_asset("viewer", "ui/index.html"),
        Some(root.join("ui/index.html"))
    );
    for path in ["", "/etc/hosts", "../viewer/run", ".hidden", "ui/way-out", "ui", "none"] {
        assert_eq!(resolve_previewer_asset("viewer", path), None, "{path:?}");
    }
    assert_eq!(resolve_previewer_asset("../viewer", "run"), None);
    ext(&["disable", "viewer"]).unwrap();
    reload();
    assert_eq!(resolve_previewer_asset("viewer", "ui/index.html"), None);
}

#[test]
fn an_agent_is_observed_where_its_program_runs() {
    let own = i32::try_from(std::process::id()).unwrap();
    let observed = |pid| agent::observe_external_agent("%1", pid, "/repo");
    assert!(observed(own).is_none(), "none is installed");
    // The test's own command line holds the name of its binary.
    let manifest = json!({"kind": "agent", "poll_ms": 5000, "process_match": {"argv_contains": ["overlord"]}});
    install("robot", manifest, r#"echo '{"state":"working","activity":"Dig"}'"#);
    assert_eq!(observed(own).unwrap().agent_id, "robot");
    // The list does not wait for the program: what that tells is there at a later look.
    let told = || observed(own).filter(|seen| seen.obs.state.is_some());
    let seen = (0..200).find_map(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        told()
    });
    let seen = seen.unwrap();
    assert_eq!(seen.obs.activity.as_deref(), Some("Dig"));
    assert_eq!(seen.obs.state.unwrap().kind, "working");
    reload();
    assert!(told().is_some(), "there is no gap while it is asked again");
    let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
    let elsewhere = observed(i32::try_from(other.id()).unwrap());
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(elsewhere.is_none(), "another program runs there");
}

#[test]
fn a_question_told_again_is_not_a_new_one() {
    let manifest = json!({"kind": "agent", "process_match": {"argv_contains": ["sleep 61.5"]}});
    install("waiter", manifest, "");
    let drop = ext_state_dir().join("waiter/7.json");
    std::fs::create_dir_all(drop.parent().unwrap()).unwrap();
    let own = i32::try_from(std::process::id()).unwrap();
    let write = || std::fs::write(&drop, r#"{"state":"needs_you"}"#).unwrap();
    let since = || agent::observe_external_agent("%7", own, "/repo").and_then(|seen| Some(seen.obs.state?.since));
    write();
    let before = std::time::SystemTime::now() - std::time::Duration::from_secs(10);
    let file = std::fs::File::options().write(true).open(&drop).unwrap();
    file.set_modified(before).unwrap();
    let mut program = std::process::Command::new("sleep").arg("61.5").spawn().unwrap();
    let earlier = since();
    write();
    let first = since();
    std::thread::sleep(std::time::Duration::from_millis(20));
    write();
    let again = since();
    program.kill().unwrap();
    program.wait().unwrap();
    assert_eq!(earlier, None, "of the program before, though the shell is older");
    assert!(first.is_some());
    assert_eq!(first, again, "a heartbeat");
}

#[test]
fn an_extension_switched_on_beside_the_daemon_stays_so() {
    ext(&["add", source("meter", json!({"kind": "quota"}), "").to_str().unwrap()]).unwrap();
    reload();
    ext(&["enable", "meter"]).unwrap();
    update_extension("codex", Some(false), BTreeMap::new(), BTreeMap::new()).unwrap();
    assert!(is_enabled("meter") && !is_enabled("codex"));
}

#[test]
fn a_quota_program_that_fails_once_keeps_what_it_told() {
    let program = r#"if [ -e told ]; then exit 1; fi; touch told
        echo '{"id":"go:me","provider":"go","updated_at":5,"windows":[{"label":"5h","remaining":40,"resets_at":null}]}'"#;
    assert!(crate::quota::check_account(&json!(["go:me", "go", [], null, null, [], 5, null])).is_err());
    install("keeper", json!({"kind": "quota"}), program);
    let first = collect_external_quotas();
    let second = collect_external_quotas();
    assert_eq!(first[0]["error"], Value::Null);
    assert_eq!(second[0]["error"], "usage unavailable");
    assert_eq!(second[0]["windows"], first[0]["windows"]);
}

#[test]
fn a_broken_extension_can_be_turned_off() {
    install("lost", json!({"kind": "quota"}), "echo '{}'");
    std::fs::remove_file(extensions_dir().join("lost/run")).unwrap();
    ext(&["enable", "lost"]).unwrap_err();
    ext(&["disable", "lost"]).unwrap();
    reload();
    assert!(!is_enabled("lost"));
    ext(&["disable", "never-there"]).unwrap_err();
}

#[test]
fn an_error_stays_until_its_extension_changes_or_runs_again() {
    install("meter", configured(), "exit 3");
    install("other", json!({"kind": "quota"}), "echo '[]'");
    collect_external_quotas();
    assert!(listed("meter")["last_error"].is_string());
    update_extension("other", Some(false), BTreeMap::new(), BTreeMap::new()).unwrap();
    assert!(
        listed("meter")["last_error"].is_string(),
        "the change was to another one"
    );
    let limit = BTreeMap::from([("limit".to_string(), json!(5))]);
    update_extension("meter", None, limit, BTreeMap::new()).unwrap();
    assert_eq!(listed("meter")["last_error"], Value::Null);
}

#[test]
fn only_a_change_of_what_tells_quotas_has_them_collected_again() {
    install("meter", configured(), "echo '[]'");
    install("robot", json!({"kind": "agent"}), "echo '{}'");
    let sources = || lock(registry()).quota_sources();
    let before = sources();
    update_extension("robot", Some(false), BTreeMap::new(), BTreeMap::new()).unwrap();
    assert!(sources() == before);
    let limit = BTreeMap::from([("limit".to_string(), json!(5))]);
    update_extension("meter", None, limit, BTreeMap::new()).unwrap();
    assert!(sources() != before);
}

#[test]
fn a_folder_that_is_not_named_like_its_extension_cannot_be_enabled() {
    install("meter", json!({"kind": "quota"}), "echo '[]'");
    std::fs::rename(extensions_dir().join("meter"), extensions_dir().join("renamed")).unwrap();
    let refused = ext(&["enable", "renamed"]).unwrap_err();
    assert!(refused.contains("extension.json says \"meter\""), "{refused}");
    ext(&["list"]).unwrap();
}
