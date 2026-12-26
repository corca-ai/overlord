//! Loopback proxy to an optional local Qwen3-ASR (MLX) voice server (`127.0.0.1:7379`).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tiny_http::{Request, Response};

use super::Http;
use super::http_util::{Resp, err, json_resp, query, with_headers, with_mutation};
use crate::fs_util::lock;
use crate::push_http::HttpClient;

const DEFAULT_VOICE_URL: &str = "http://127.0.0.1:7379";
const HEALTH_TTL: Duration = Duration::from_secs(10);
const MAX_AUDIO_JSON_BYTES: usize = 12 * 1024 * 1024;
const MAX_CHUNK_JSON_BYTES: usize = 2 * 1024 * 1024;
const MAX_CTRL_JSON_BYTES: usize = 16 * 1024;
const TRANSCRIBE_TIMEOUT_MS: i64 = 45_000;
const CHUNK_TIMEOUT_MS: i64 = 20_000;
const CANCEL_TIMEOUT_MS: i64 = 5_000;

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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamStartReq {
    #[serde(default)]
    language: String,
    #[serde(default)]
    context: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamChunkReq {
    stream_id: String,
    #[serde(default)]
    pcm_s16le_base64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamCancelReq {
    stream_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeakerEnrollReq {
    /// The name the page gives the sample on every host.
    #[serde(default)]
    id: Option<String>,
    pcm_s16le_base64: String,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeakerRenameReq {
    id: String,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeakerDeleteReq {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyReq {}

#[derive(Serialize)]
struct UpstreamReq<'a> {
    audio_base64: &'a str,
    mime: &'a str,
    language: &'a str,
    context: &'a str,
}

fn is_valid_sample_id(id: &str) -> bool {
    let Some(num) = id.strip_prefix("sample_") else {
        return false;
    };
    !num.is_empty() && num.len() <= 12 && num.bytes().all(|b| b.is_ascii_digit())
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

fn forward_json(base: &str, path: &str, payload: &[u8], timeout_ms: i64) -> Result<Value, (u16, String)> {
    let mut client = HttpClient::new().ok_or_else(|| (500, "http client unavailable".to_string()))?;
    let (status, resp) = client
        .post(
            &format!("{base}{path}"),
            &["Content-Type: application/json"],
            payload,
            timeout_ms,
        )
        .map_err(|e| {
            *lock(health_cache()) = Some((Instant::now(), false));
            (503, format!("voice server unreachable: {e}"))
        })?;
    let parsed: Value = serde_json::from_str(&resp).unwrap_or_else(|_| json!({ "error": resp }));
    if (200..=299).contains(&status) {
        return Ok(parsed);
    }
    let msg = parsed["error"].as_str().unwrap_or("transcription failed").to_string();
    let code = if status == 400 || status == 404 { status } else { 502 };
    Err((code, msg))
}

fn respond_voice(host: &str, res: Result<Value, (u16, String)>) -> Resp {
    match res {
        Ok(mut v) => {
            if let Some(obj) = v.as_object_mut() {
                obj.insert("host".into(), json!(host));
            }
            json_resp(200, &v)
        }
        Err((code, msg)) => err(code, &msg),
    }
}

fn proxy_json(host: &str, path: &str, payload: &Value, timeout_ms: i64) -> Resp {
    let Some(base) = voice_base_url() else {
        return err(503, "voice server disabled (non-loopback OVERLORD_VOICE_URL)");
    };
    let Ok(bytes) = serde_json::to_vec(payload) else {
        return err(500, "encode failed");
    };
    respond_voice(host, forward_json(&base, path, &bytes, timeout_ms))
}

impl Http {
    pub(super) fn api_transcribe(&self, req: &mut Request) -> Resp {
        with_mutation(req, MAX_AUDIO_JSON_BYTES, |body: TranscribeReq| {
            if body.audio_base64.is_empty() {
                return err(400, "audio_base64 required");
            }
            let ctx: String = body.context.trim().chars().take(2000).collect();
            let payload = json!(UpstreamReq {
                audio_base64: &body.audio_base64,
                mime: if body.mime.is_empty() { "audio/webm" } else { &body.mime },
                language: body.language.trim(),
                context: &ctx,
            });
            proxy_json(&self.cfg.name, "/transcribe", &payload, TRANSCRIBE_TIMEOUT_MS)
        })
    }

    pub(super) fn api_transcribe_speaker_status(&self) -> Resp {
        let Some(base) = voice_base_url() else {
            return err(503, "voice server disabled (non-loopback OVERLORD_VOICE_URL)");
        };
        let body = HttpClient::new().and_then(|mut c| c.get(&format!("{base}/speaker/status"), 2_000));
        let Some(raw) = body else {
            return err(503, "voice server unreachable");
        };
        let parsed: Value = serde_json::from_slice(&raw)
            .unwrap_or_else(|_| json!({ "available": false, "enabled": false, "samples": 0 }));
        respond_voice(&self.cfg.name, Ok(parsed))
    }

    pub(super) fn api_transcribe_speaker_sample(&self, url: &str) -> Resp {
        let Some(id) = query(url).remove("id") else {
            return err(400, "id required");
        };
        if !is_valid_sample_id(&id) {
            return err(400, "invalid sample id");
        }
        let Some(base) = voice_base_url() else {
            return err(503, "voice server disabled (non-loopback OVERLORD_VOICE_URL)");
        };
        let Some(wav) = HttpClient::new().and_then(|mut c| c.get(&format!("{base}/speaker/sample?id={id}"), 5_000))
        else {
            return err(404, "sample not found");
        };
        with_headers(
            Response::from_data(wav).with_status_code(200),
            &[("Content-Type", "audio/wav"), ("Cache-Control", "no-store")],
        )
    }

    pub(super) fn api_transcribe_stream(&self, path: &str, req: &mut Request) -> Resp {
        if path.starts_with("/api/transcribe/speaker/") {
            return self.api_transcribe_speaker_post(path, req);
        }
        match path {
            "/api/transcribe/start" => with_mutation(req, MAX_CTRL_JSON_BYTES, |b: StreamStartReq| {
                let ctx: String = b.context.trim().chars().take(2000).collect();
                let payload = json!({ "language": b.language.trim(), "context": ctx });
                proxy_json(&self.cfg.name, "/stream/start", &payload, TRANSCRIBE_TIMEOUT_MS)
            }),
            "/api/transcribe/chunk" => self.proxy_stream_pcm(req, "/stream/chunk", CHUNK_TIMEOUT_MS),
            "/api/transcribe/finish" => self.proxy_stream_pcm(req, "/stream/finish", TRANSCRIBE_TIMEOUT_MS),
            "/api/transcribe/cancel" => with_mutation(req, MAX_CTRL_JSON_BYTES, |b: StreamCancelReq| {
                proxy_json(
                    &self.cfg.name,
                    "/stream/cancel",
                    &json!({ "stream_id": b.stream_id }),
                    CANCEL_TIMEOUT_MS,
                )
            }),
            _ => err(404, "not found"),
        }
    }

    fn api_transcribe_speaker_post(&self, path: &str, req: &mut Request) -> Resp {
        match path {
            "/api/transcribe/speaker/enroll" => with_mutation(req, MAX_CHUNK_JSON_BYTES, |b: SpeakerEnrollReq| {
                let payload = json!({ "id": b.id, "pcm_s16le_base64": b.pcm_s16le_base64, "label": b.label.trim() });
                proxy_json(&self.cfg.name, "/speaker/enroll", &payload, TRANSCRIBE_TIMEOUT_MS)
            }),
            "/api/transcribe/speaker/rename" => with_mutation(req, MAX_CTRL_JSON_BYTES, |b: SpeakerRenameReq| {
                let payload = json!({ "id": b.id, "label": b.label.trim() });
                proxy_json(&self.cfg.name, "/speaker/rename", &payload, CHUNK_TIMEOUT_MS)
            }),
            "/api/transcribe/speaker/delete" => with_mutation(req, MAX_CTRL_JSON_BYTES, |b: SpeakerDeleteReq| {
                proxy_json(
                    &self.cfg.name,
                    "/speaker/delete",
                    &json!({ "id": b.id }),
                    TRANSCRIBE_TIMEOUT_MS,
                )
            }),
            "/api/transcribe/speaker/clear" => with_mutation(req, MAX_CTRL_JSON_BYTES, |_b: EmptyReq| {
                proxy_json(&self.cfg.name, "/speaker/clear", &json!({}), CHUNK_TIMEOUT_MS)
            }),
            _ => err(404, "not found"),
        }
    }

    fn proxy_stream_pcm(&self, req: &mut Request, upstream: &str, timeout_ms: i64) -> Resp {
        with_mutation(req, MAX_CHUNK_JSON_BYTES, |b: StreamChunkReq| {
            if b.stream_id.is_empty() {
                return err(400, "stream_id required");
            }
            let payload = json!({ "stream_id": b.stream_id, "pcm_s16le_base64": b.pcm_s16le_base64 });
            proxy_json(&self.cfg.name, upstream, &payload, timeout_ms)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_is_enrolled_and_played_by_the_name_the_page_gives_it() {
        let body = json!({ "id": "sample_1766700000", "pcm_s16le_base64": "AAA=", "label": "me" });
        let asked: SpeakerEnrollReq = serde_json::from_value(body).unwrap();
        assert!(is_valid_sample_id(&asked.id.unwrap()));
        assert!(is_valid_sample_id("sample_01"));
        assert!(!is_valid_sample_id("sample_../1"));
        assert!(!is_valid_sample_id("sample_1234567890123"));
    }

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
