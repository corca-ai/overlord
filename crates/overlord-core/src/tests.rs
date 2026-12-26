use crate::config::{
    ExtSecrets, ExtensionEntry, ExtensionsConfig, discover_extensions, load_extensions_config, load_secrets,
    resolve_runtime_config, save_extensions_config, save_secrets, to_public_extension,
};
use crate::manifest::{API_VERSION, ExtensionKind, ExtensionManifest, check_requires};
use crate::runner::{DEFAULT_MAX_STDOUT, read_file_drop, run_cli};
use crate::traits::Observation;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("overlord-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn parse_manifest(v: Value) -> ExtensionManifest {
    serde_json::from_value(v).unwrap()
}

fn write_ntfy_fixture(root: &std::path::Path) {
    let ext_dir = root.join("extensions/ntfy");
    std::fs::create_dir_all(&ext_dir).unwrap();
    let manifest = json!({
        "api_version": 1, "id": "ntfy", "kind": "notifier", "command": "./notify.sh",
        "config": { "topic_url": { "type": "string", "secret": true }, "prefix": { "type": "string" } }
    });
    std::fs::write(ext_dir.join("extension.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
}

#[test]
fn manifest_validates_version_id_and_kind_rules() {
    let ok = parse_manifest(
        json!({"api_version": API_VERSION, "id": "ntfy-alerts", "kind": "notifier", "command": "./notify.sh"}),
    );
    assert!(ok.validate().is_ok());
    let bad_ver =
        parse_manifest(json!({"api_version": 99, "id": "ntfy", "kind": "notifier", "command": "./notify.sh"}));
    assert!(bad_ver.validate().is_err());
    let bad_preview = parse_manifest(
        json!({"api_version": 1, "id": "csv-view", "kind": "previewer", "entry": "../x.html", "globs": ["*.csv"]}),
    );
    assert!(bad_preview.validate().is_err());
    let bad_poll = parse_manifest(json!({"api_version": 1, "id": "fast-agent", "kind": "agent", "poll_ms": 500}));
    assert!(bad_poll.validate().is_err());
}

#[test]
fn discover_defaults_to_opt_in() {
    let root = temp_dir("discover-optin");
    write_ntfy_fixture(&root);
    let cfg = load_extensions_config(&root.join("extensions.json"));
    let found = discover_extensions(&root.join("extensions"), &cfg);
    assert_eq!(found.len(), 1);
    assert!(!found[0].enabled);
    assert_eq!(found[0].manifest.kind, ExtensionKind::Notifier);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn secrets_are_resolved_for_runtime_and_hidden_from_public() {
    let root = temp_dir("discover-sec");
    write_ntfy_fixture(&root);
    let (cfg_path, sec_path) = (root.join("extensions.json"), root.join("ext-secrets.json"));
    let mut cfg = ExtensionsConfig::default();
    let entry = ExtensionEntry {
        enabled: true,
        config: BTreeMap::from([("prefix".into(), json!("[overlord]"))]),
    };
    cfg.extensions.insert("ntfy".into(), entry);
    save_extensions_config(&cfg_path, &cfg).unwrap();
    let mut secrets = ExtSecrets::default();
    secrets.secrets.insert(
        "ntfy".into(),
        BTreeMap::from([("topic_url".into(), "https://secret".into())]),
    );
    save_secrets(&sec_path, &secrets).unwrap();
    let (rcfg, rsec) = (load_extensions_config(&cfg_path), load_secrets(&sec_path));
    let found = discover_extensions(&root.join("extensions"), &rcfg);
    let runtime = resolve_runtime_config(&found[0].manifest, &rcfg, &rsec);
    let public = to_public_extension(&found[0], &rcfg, &rsec, false);
    assert_eq!(
        (&runtime["topic_url"], &runtime["prefix"]),
        (&json!("https://secret"), &json!("[overlord]"))
    );
    assert!(public.config["topic_url"].value.is_none() && public.config["topic_url"].configured);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn secrets_file_uses_owner_only_permissions() {
    let root = temp_dir("perms");
    let sec_path = root.join("ext-secrets.json");
    save_secrets(&sec_path, &ExtSecrets::default()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&sec_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stateless_cli_runner_enforces_json_timeout_and_size_limit() {
    let root = temp_dir("runner");
    let out = run_cli(&root, "cat", &json!({"ok": true}), 2_000, DEFAULT_MAX_STDOUT).unwrap();
    assert_eq!(out["ok"], true);
    assert!(run_cli(&root, "sleep 2", &json!({}), 80, DEFAULT_MAX_STDOUT).is_err());
    assert!(run_cli(&root, "printf '0123456789'", &json!({}), 2_000, 4).is_err());
    // Large stdin payload (> OS pipe buffer) must not deadlock when child ignores stdin.
    let big = json!({"pad": "x".repeat(128 * 1024)});
    let fast = run_cli(&root, "printf '{\"ok\":true}'", &big, 2_000, DEFAULT_MAX_STDOUT).unwrap();
    assert_eq!(fast["ok"], true);
    let loud = "head -c 300000 /dev/zero | tr '\\0' x >&2; printf '{\"ok\":true}'";
    let loud = run_cli(&root, loud, &json!({}), 5_000, DEFAULT_MAX_STDOUT).unwrap();
    assert_eq!(loud["ok"], true, "much is written to stderr");
    // Backgrounded grandchild holding stdout open must not hang run_cli.
    let bg = run_cli(
        &root,
        "sleep 30 & printf '{\"ok\":true}'",
        &json!({}),
        2_000,
        DEFAULT_MAX_STDOUT,
    )
    .unwrap();
    assert_eq!(bg["ok"], true);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn file_drop_reads_valid_pane_observation_and_rejects_traversal() {
    let root = temp_dir("drop");
    std::fs::create_dir_all(root.join("my-agent")).unwrap();
    let obs = Observation {
        agent_id: Some("my-agent".into()),
        state: Some("working".into()),
        ..Observation::default()
    };
    std::fs::write(root.join("my-agent/42.json"), serde_json::to_vec(&obs).unwrap()).unwrap();
    let file = root.join("my-agent/42.json");
    let written = std::time::SystemTime::now() - std::time::Duration::from_secs(360);
    let dated = std::fs::File::options().write(true).open(&file).unwrap();
    dated.set_modified(written).unwrap();
    let read = |born| read_file_drop(&root, "my-agent", "%42", born);
    let minute = std::time::Duration::from_secs(60);
    let written_ms = written.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert_eq!(read(Some(written - minute)), Some((obs, written_ms)));
    assert!(read(Some(written + minute)).is_none(), "about an earlier program");
    assert!(read(None).is_none(), "nobody knows whether the program still runs");
    assert!(read_file_drop(&root, "my-agent", "../etc/passwd", None).is_none());
    assert!(!check_requires(&["definitely-nonexistent-overlord-bin-xyz".into()]).is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_damaged_file_is_not_written_over() {
    let root = temp_dir("damaged");
    let (cfg_path, sec_path) = (root.join("extensions.json"), root.join("ext-secrets.json"));
    std::fs::write(&cfg_path, "").unwrap();
    save_extensions_config(&cfg_path, &ExtensionsConfig::default()).unwrap();
    let damaged = r#"{"secrets": {"ntfy": {"topic_url": "https://secret"},}}"#;
    std::fs::write(&sec_path, damaged).unwrap();
    let error = save_secrets(&sec_path, &load_secrets(&sec_path)).unwrap_err();
    assert!(error.contains("ext-secrets.json is damaged"), "{error}");
    assert!(!error.contains("https://secret"), "{error}");
    assert_eq!(std::fs::read_to_string(&sec_path).unwrap(), damaged);
    let _ = std::fs::remove_dir_all(&root);
}
