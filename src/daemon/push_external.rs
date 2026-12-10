//! Local adapter for targeted external notifications.

use serde::Deserialize;
use serde_json::json;
use std::sync::{Mutex, TryLockError};
use tiny_http::Request;

use super::Http;
use super::http_util::{Resp, err, header, json_resp, with_mutation};

static EXTERNAL_SEND: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnsubReq {
    endpoint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadinessReq {
    endpoint: String,
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushSendReq {
    title: String,
    body: String,
    url: String,
    tag: String,
    endpoints: Vec<String>,
}

fn trusted_push_origin(origin: &str) -> Option<&str> {
    let host = origin.strip_prefix("https://")?;
    (!host.is_empty()
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b':' | b'[' | b']')))
    .then_some(origin)
}

fn valid_push_url(url: &str, origin: Option<&str>, prefix: Option<&str>) -> bool {
    let Some(prefix) = prefix.filter(|p| {
        p.starts_with('/')
            && p.ends_with('/')
            && !p.starts_with("//")
            && !p.contains("//")
            && p.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'-' | b'_'))
    }) else {
        return false;
    };
    if url.starts_with("//")
        || url.contains('\\')
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || ["%2e", "%2f", "%5c"]
            .iter()
            .any(|encoded| url.to_ascii_lowercase().contains(encoded))
        || url.split(['/', '?', '#']).any(|segment| matches!(segment, "." | ".."))
    {
        return false;
    }
    if url.starts_with(prefix) {
        return true;
    }
    origin
        .and_then(trusted_push_origin)
        .is_some_and(|origin| url.strip_prefix(origin).is_some_and(|path| path.starts_with(prefix)))
}

fn valid_external_push(body: &PushSendReq, origin: Option<&str>, prefix: Option<&str>) -> bool {
    valid_push_url(&body.url, origin, prefix)
        && body.url.len() <= 2048
        && !body.title.is_empty()
        && body.title.len() <= 256
        && body.body.len() <= 2048
        && !body.tag.is_empty()
        && body.tag.len() <= 256
        && body.endpoints.len() <= 16
        && body.endpoints.iter().all(|endpoint| endpoint.len() <= 2048)
}

fn direct_local(req: &Request) -> bool {
    req.remote_addr().is_some_and(|addr| addr.ip().is_loopback())
        && header(req, "Origin").is_none()
        && header(req, "X-Forwarded-For").is_none()
}

fn readiness(
    subscribed: bool,
    enabled: bool,
    url: &str,
    origin: Option<&str>,
    prefix: Option<&str>,
) -> serde_json::Value {
    let destination_allowed = url.len() <= 2048 && valid_push_url(url, origin, prefix);
    json!({"subscribed": subscribed, "enabled": enabled, "destination_allowed": destination_allowed,
        "ready": subscribed && enabled && destination_allowed})
}

pub(super) fn external_origin() -> Option<String> {
    let origin = std::env::var("OVERLORD_PUSH_EXTERNAL_ORIGIN").ok()?;
    trusted_push_origin(&origin).map(str::to_owned)
}

impl Http {
    pub(super) fn api_push_send(&self, req: &mut Request) -> Resp {
        // Only a direct local process can use this adapter. The general peer
        // check has already verified the socket owner where supported.
        if !direct_local(req) {
            return err(403, "direct local request required");
        }
        with_mutation(req, 40 * 1024, |body: PushSendReq| {
            let origin = std::env::var("OVERLORD_PUSH_EXTERNAL_ORIGIN").ok();
            let prefix = std::env::var("OVERLORD_PUSH_EXTERNAL_PATH_PREFIX").ok();
            if !valid_external_push(&body, origin.as_deref(), prefix.as_deref()) {
                return err(400, "invalid push");
            }
            let _permit = match EXTERNAL_SEND.try_lock() {
                Ok(permit) => permit,
                Err(TryLockError::Poisoned(error)) => error.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    let count = body.endpoints.iter().collect::<std::collections::HashSet<_>>().len();
                    return json_resp(
                        200,
                        &json!({ "ok": true, "sent": 0, "rejected": 0,
                    "unknown": 0, "not_attempted": count }),
                    );
                }
            };
            let result = crate::push::send_to(&body.title, &body.body, &body.url, &body.tag, &body.endpoints);
            json_resp(
                200,
                &json!({ "ok": true, "sent": result.sent, "rejected": result.rejected,
                "unknown": result.unknown, "not_attempted": result.not_attempted }),
            )
        })
    }

    pub(super) fn api_push_contains(&self, req: &mut Request) -> Resp {
        if !direct_local(req) {
            return err(403, "direct local request required");
        }
        with_mutation(req, 4 * 1024, |body: UnsubReq| {
            json_resp(
                200,
                &json!({ "subscribed": crate::push::contains_subscription(&body.endpoint) }),
            )
        })
    }

    pub(super) fn api_push_readiness(&self, req: &mut Request) -> Resp {
        if !direct_local(req) {
            return err(403, "direct local request required");
        }
        with_mutation(req, 8 * 1024, |body: ReadinessReq| {
            let origin = std::env::var("OVERLORD_PUSH_EXTERNAL_ORIGIN").ok();
            let prefix = std::env::var("OVERLORD_PUSH_EXTERNAL_PATH_PREFIX").ok();
            json_resp(
                200,
                &readiness(
                    crate::push::contains_subscription(&body.endpoint),
                    crate::ext::is_enabled("web-push"),
                    &body.url,
                    origin.as_deref(),
                    prefix.as_deref(),
                ),
            )
        })
    }
}

#[cfg(test)]
mod external_push_tests {
    use super::{readiness, valid_push_url};

    #[test]
    fn busy_external_send_leaves_dashboard_responsive_and_recovers() {
        const CHILD: &str = "OVERLORD_TEST_BUSY_SEND_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "daemon::push_external::external_push_tests::busy_external_send_leaves_dashboard_responsive_and_recovers"])
                .env(CHILD, "1")
                .env("OVERLORD_PUSH_EXTERNAL_PATH_PREFIX", "/")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        busy_child();
    }

    fn busy_child() {
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        let server = Arc::new(tiny_http::Server::http("127.0.0.1:0").unwrap());
        let address = server.server_addr().to_ip().unwrap();
        let cfg = super::super::Config {
            listen: address.to_string(),
            name: "test".into(),
            peers: vec![],
        };
        let http = super::super::build_http(cfg, Arc::new(Mutex::new(Default::default())));
        let worker = std::thread::spawn(move || {
            for _ in 0..3 {
                let req = server.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
                http.handle(req);
            }
        });
        let permit = super::EXTERNAL_SEND.lock().unwrap();
        let body = r#"{"title":"test","body":"test","url":"/app/","tag":"test","endpoints":["endpoint","endpoint"]}"#;
        let busy = request(address, "POST", "/api/push/send", body);
        assert!(busy.contains(r#""not_attempted":1"#), "{busy}");
        request(address, "GET", "/api/push/external-origin", "");
        drop(permit);
        let later = request(address, "POST", "/api/push/send", body);
        assert!(later.contains(r#""not_attempted":1"#), "{later}");
        worker.join().unwrap();
    }

    fn request(address: std::net::SocketAddr, method: &str, path: &str, body: &str) -> String {
        use std::io::{Read, Write};
        use std::time::Duration;
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: {address}\r\nX-Overlord: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        reply
    }

    #[test]
    fn readiness_checks_the_entire_application_path() {
        let origin = Some("https://example.test");
        let check = |url, prefix| readiness(true, true, url, origin, Some(prefix))["ready"] == true;
        assert!(!check("https://example.test/agent-company/", "/agent-company/other/"));
        assert!(check("https://example.test/agent-company/", "/agent-company/"));
        assert!(check(
            "https://example.test/agent-company/repository/thread",
            "/agent-company/"
        ));
    }

    #[test]
    fn readiness_requires_membership_enabled_push_and_allowed_destination() {
        let check = |subscribed, enabled, prefix| {
            readiness(
                subscribed,
                enabled,
                "https://example.test/app/thread",
                Some("https://example.test"),
                prefix,
            )
        };
        assert_eq!(check(true, true, Some("/app/"))["ready"], true);
        assert_eq!(check(false, true, Some("/app/"))["subscribed"], false);
        assert_eq!(check(false, true, Some("/app/"))["ready"], false);
        assert_eq!(check(true, false, Some("/app/"))["enabled"], false);
        assert_eq!(check(true, false, Some("/app/"))["ready"], false);
        assert_eq!(check(true, true, None)["destination_allowed"], false);
        assert_eq!(check(true, true, None)["ready"], false);
    }

    #[test]
    fn destinations_stay_within_the_configured_path_and_trusted_origin() {
        let trusted = Some("https://example.test:8443");
        let prefix = Some("/app/");
        assert!(valid_push_url("/app/repo/thread", None, prefix));
        assert!(valid_push_url(
            "https://example.test:8443/app/repo/thread",
            trusted,
            prefix
        ));
        for path in [
            "//evil.test/app/",
            "/app/../api/keys",
            "/app/%2e%2e/api/keys",
            "/app/\\evil",
            "https://example.test:8443.evil.test/app/",
            "https://example.test:8443@evil.test/app/",
            "https://evil.test/app/",
        ] {
            assert!(!valid_push_url(path, trusted, prefix), "{path}");
        }
        assert!(!valid_push_url("//evil.test/path", None, Some("/")));
        assert!(!valid_push_url("/app/", None, None));
        assert!(!valid_push_url("/app/", None, Some("/app/../")));
        assert!(!valid_push_url("https://example.test/app/", None, prefix));
        assert!(!valid_push_url(
            "https://evil.test/app/",
            Some("https://evil.test/"),
            prefix
        ));
    }
}
