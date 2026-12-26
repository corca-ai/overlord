//! Accounts whose quota an extension tells.

use super::{enabled_external, set_last_error};
use crate::fs_util::lock;
use overlord_core::{DEFAULT_MAX_STDOUT, ExtensionKind, run_cli};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What each extension told last, for when it fails.
type Told = BTreeMap<String, Value>;

/// Runs the `quota` extensions. One that fails keeps the account it told before, marked so.
pub fn collect_external_quotas() -> Vec<Value> {
    static TOLD: Mutex<Told> = Mutex::new(Told::new());
    let before = std::mem::take(&mut *lock(&TOLD));
    let mut told = Told::new();
    for (manifest, dir, config) in enabled_external(ExtensionKind::Quota) {
        let Some(cmd) = manifest.command.as_deref() else {
            continue;
        };
        let input = json!({ "config": config, "now_ms": crate::now_ms() });
        let answer = run_cli(&dir, cmd, &input, manifest.timeout_ms, DEFAULT_MAX_STDOUT)
            .and_then(|account| crate::quota::check_account(&account).map(|()| account));
        set_last_error(&manifest.id, answer.as_ref().err().cloned());
        let account = answer.ok().or_else(|| {
            let mut kept = before.get(&manifest.id)?.clone();
            kept["error"] = json!("usage unavailable");
            Some(kept)
        });
        if let Some(account) = account {
            told.insert(manifest.id, account);
        }
    }
    let accounts = told.values().cloned().collect();
    *lock(&TOLD) = told;
    accounts
}
