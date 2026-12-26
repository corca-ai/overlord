//! Tailnet status discovery via `tailscale status --json`.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use super::Http;
use super::subproc::output_within;

fn tailscale_bin() -> &'static str {
    static BIN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        [
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ]
        .iter()
        .find(|c| std::path::Path::new(c).exists())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "tailscale".into())
    })
}

fn fetch_tailscale_status() -> Result<Value, String> {
    // Via sh: the app-bundle CLI started directly by a LaunchAgent may decide it is the GUI and print nothing.
    let out = output_within(
        std::process::Command::new("/bin/sh")
            .args(["-c", "exec \"$0\" status --json", tailscale_bin()])
            .stdin(std::process::Stdio::null()),
        Duration::from_secs(2),
    )
    .map_err(|e| format!("tailscale: {e}"))?;
    serde_json::from_slice(&out.stdout).map_err(|e| {
        let stderr = String::from_utf8_lossy(&out.stderr);
        format!(
            "tailscale status: {e}: {}",
            stderr.trim().chars().take(300).collect::<String>()
        )
    })
}

fn extract_hosts(st: &Value) -> Map<String, Value> {
    let mut hosts = Map::new();
    // A node somebody shares from another tailnet may have the name of a host of ours.
    let suffix = st.get("MagicDNSSuffix").and_then(Value::as_str).unwrap_or("");
    let ours = |name: &&str| name.trim_end_matches('.').ends_with(suffix);
    let nodes = st
        .get("Peer")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|m| m.values())
        .chain(st.get("Self"));
    for n in nodes {
        let Some(name) = n
            .get("DNSName")
            .and_then(Value::as_str)
            .filter(ours)
            .and_then(|d| d.split('.').next())
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        let last_seen = n
            .get("LastSeen")
            .and_then(Value::as_str)
            .filter(|s| !s.starts_with("0001-"));
        hosts.insert(
            name.to_string(),
            json!({ "online": n.get("Online").and_then(Value::as_bool), "last_seen": last_seen }),
        );
    }
    hosts
}

impl Http {
    /// Tailnet view of every node (online / last seen), from `tailscale status --json`.
    /// Requested by the page only while some host is unreachable; cached for 10 s.
    pub(super) fn tailnet(&self) -> Result<Value, String> {
        let mut cache = self
            .tailnet_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, v)) = cache.as_ref()
            && at.elapsed() < Duration::from_secs(10)
        {
            return Ok(v.clone());
        }
        let st = fetch_tailscale_status()?;
        let v = json!({ "observer": self.cfg.name, "hosts": extract_hosts(&st) });
        *cache = Some((Instant::now(), v.clone()));
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_shared_from_another_tailnet_does_not_pass_for_a_host_of_ours() {
        let status = json!({
            "MagicDNSSuffix": "mine.ts.net",
            "Self": {"DNSName": "mac.mine.ts.net.", "Online": true},
            "Peer": {
                "a": {"DNSName": "studio.mine.ts.net.", "Online": true},
                "b": {"DNSName": "studio.friend.ts.net.", "Online": false},
            },
        });
        let hosts = extract_hosts(&status);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts["studio"]["online"], true);
    }
}
