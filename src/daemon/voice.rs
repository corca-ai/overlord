//! Loopback proxy to an optional local Qwen3-ASR (MLX) voice server (`127.0.0.1:7379`).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, json_resp, with_mutation};
use crate::fs_util::lock;
use crate::push_http::HttpClient;

const DEFAULT_VOICE_URL: &str = "http://127.0.0.1:7379";
const HEALTH_TTL: Duration = Duration::from_secs(10);
const MAX_AUDIO_JSON_BYTES: usize = 12 * 1024 * 1024;
const TRANSCRIBE_TIMEOUT_MS: i64 = 45_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TranscribeReq {
    audio_base64: String,
    #[serde(default)]
    mime: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    context: String,
}

#[derive(Serialize)]
struct UpstreamReq<'a> {
    audio_base64: &'a str,
    mime: &'a str,
    language: &'a str,
    context: &'a str,
}

fn is_loopback_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    host_port.starts_with("127.0.0.1:") || host_port.starts_with("localhost:") || host_port.starts_with("[::1]:")
}

fn voice_base_url() -> Option<String> {
    let raw = std::env::var("OVERLORD_VOICE_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_VOICE_URL.to_string());
    let trimmed = raw.trim().trim_end_matches('/').to_string();
    is_loopback_http(&trimmed).then_some(trimmed)
}

fn health_cache() -> &'static Mutex<Option<(Instant, bool)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Checks whether a local loopback voice server is reachable (cached 10s, zero background polling).
pub(super) fn voice_available() -> bool {
    let Some(base) = voice_base_url() else {
        return false;
    };
    if let Some((at, ok)) = *lock(health_cache())
        && at.elapsed() < HEALTH_TTL
    {
        return ok;
    }
    let ok = HttpClient::new()
        .and_then(|mut c| c.get(&format!("{base}/health"), 250))
        .is_some();
    *lock(health_cache()) = Some((Instant::now(), ok));
    ok
}

fn forward_transcribe(base: &str, body: &TranscribeReq) -> Result<Value, (u16, String)> {
    let ctx: String = body.context.trim().chars().take(2000).collect();
    let payload = serde_json::to_vec(&UpstreamReq {
        audio_base64: &body.audio_base64,
        mime: if body.mime.is_empty() { "audio/webm" } else { &body.mime },
        language: body.language.trim(),
        context: &ctx,
    })
    .map_err(|e| (500, format!("encode failed: {e}")))?;
    let mut client = HttpClient::new().ok_or_else(|| (500, "http client unavailable".to_string()))?;
    let (status, resp) = client
        .post(
            &format!("{base}/transcribe"),
            &["Content-Type: application/json"],
            &payload,
            TRANSCRIBE_TIMEOUT_MS,
        )
        .map_err(|e| {
            *lock(health_cache()) = Some((Instant::now(), false));
            (503, format!("voice server unreachable: {e}"))
        })?;
    let parsed: Value = serde_json::from_str(&resp).unwrap_or_else(|_| json!({ "error": resp }));
    if (200..=299).contains(&status) {
        Ok(parsed)
    } else {
        let msg = parsed["error"].as_str().unwrap_or("transcription failed").to_string();
        Err((if status == 400 { 400 } else { 502 }, msg))
    }
}

impl Http {
    pub(super) fn api_transcribe(&self, req: &mut Request) -> Resp {
        with_mutation(req, MAX_AUDIO_JSON_BYTES, |body: TranscribeReq| {
            if body.audio_base64.is_empty() {
                return err(400, "audio_base64 required");
            }
            let Some(base) = voice_base_url() else {
                return err(503, "voice server disabled (non-loopback OVERLORD_VOICE_URL)");
            };
            match forward_transcribe(&base, &body) {
                Ok(mut v) => {
                    if let Some(obj) = v.as_object_mut() {
                        obj.insert("host".into(), json!(self.cfg.name));
                    }
                    json_resp(200, &v)
                }
                Err((code, msg)) => err(code, &msg),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_url_guard_allows_only_local_http() {
        assert!(is_loopback_http("http://127.0.0.1:7379"));
        assert!(is_loopback_http("http://localhost:7379"));
        assert!(is_loopback_http("http://[::1]:7379"));
        assert!(!is_loopback_http("https://127.0.0.1:7379"));
        assert!(!is_loopback_http("http://192.168.1.2:7379"));
        assert!(!is_loopback_http("http://example.com:7379"));
    }
}
