//! HTTP request dispatch, CORS/origin checks, live stream handoff, and core API handlers.

use std::time::Instant;

use serde::Deserialize;
use serde_json::{Value, json};
use tiny_http::{Method, Request, Response};

use super::Http;
use super::assets::{GHOSTTY_EXT, GHOSTTY_JS, GHOSTTY_WASM, serve_static, serve_web_asset};
use super::feed::Asked;
use super::http_util::{
    Resp, add_cors_headers, add_header, add_security_headers, err, gzip_text, header, json_resp, query, with_headers,
    with_mutation,
};
use super::scan::{Session, requested_panes, session_json};
use super::seen::{save_seen, stop_fingerprint, sync_seen};
use crate::fs_util::lock;
use crate::{live, procs, tmux};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnsubReq {
    endpoint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeenReq {
    pane: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveReq {
    source: String,
    target: String,
    mode: String,
}

pub(super) fn prepare_live(url: &str) -> Result<(live::Target, live::Slot), Resp> {
    let q = query(url);
    let pane = q.get("pane").ok_or_else(|| err(400, "pane required"))?;
    let pane = requested_panes(&[pane]).pop().ok_or_else(|| err(404, "unknown pane"))?;
    let pid = pane.pid;
    if !live::valid_id(&pane.id, '%') || !live::valid_id(&pane.session_id, '$') {
        return Err(err(400, "invalid tmux identifier"));
    }
    let started = procs::bsd_info(pid).ok_or_else(|| err(404, "pane ended"))?.start_secs;
    let slot = live::Slot::acquire().ok_or_else(|| err(429, "too many live viewers"))?;
    Ok((
        live::Target {
            pane: pane.id,
            session: pane.session_id,
            pid,
            started,
        },
        slot,
    ))
}

const VALID_MOVE_MODES: &[&str] = &[
    "swap",
    "join",
    "before",
    "after",
    "new-window",
    "window-before",
    "window-after",
];

fn validate_pane_move(m: &MoveReq) -> Result<(), Resp> {
    let same_pane_ok = matches!(m.mode.as_str(), "new-window" | "window-before" | "window-after");
    if !live::valid_id(&m.source, '%') || !live::valid_id(&m.target, '%') || (!same_pane_ok && m.source == m.target) {
        return Err(err(400, "invalid panes"));
    }
    let needed: Vec<&str> = if m.source == m.target {
        vec![&m.source]
    } else {
        vec![&m.source, &m.target]
    };
    if requested_panes(&needed).len() != needed.len() {
        return Err(err(404, "unknown pane"));
    }
    if !VALID_MOVE_MODES.contains(&m.mode.as_str()) {
        return Err(err(400, "invalid move mode"));
    }
    Ok(())
}

/// Whether a POST means a person is at a dashboard, which holds back Web Push for a
/// moment. Browsers always send `Origin` with a POST; keys sent without one come from
/// a server-side client, and nobody is watching those panes.
pub(super) fn shows_user_presence(path: &str, has_origin: bool) -> bool {
    matches!(path, "/api/file" | "/api/seen" | "/api/pointer") || (path == "/api/keys" && has_origin)
}

/// Another host asks, and not for somebody who looks at this moment.
fn is_watcher(q: &std::collections::HashMap<String, String>) -> bool {
    q.get("watcher").is_some_and(|v| v == "1")
}

fn refuse_stream(req: Request, origin: Option<&str>, mut response: Resp) {
    add_header(&mut response, "Cache-Control", "no-store");
    add_header(&mut response, "Vary", "Origin");
    if let Some(origin) = origin {
        add_header(&mut response, "Access-Control-Allow-Origin", origin);
    }
    let _ = req.respond(response);
}

/// More than there may be memory for. Every route has a smaller limit of its own.
const MAX_BODY: u64 = 256 * 1024 * 1024;

pub(super) fn oversized(req: &Request) -> bool {
    header(req, "Content-Length").is_some_and(|length| length.parse::<u64>().is_ok_and(|length| length > MAX_BODY))
}

/// `tiny_http` reads what is left of a body when it lets go of the request, into a buffer
/// as large as the length the request claims. A false claim would end the daemon, so such a
/// request is answered and never let go of: it costs its connection for good, and no memory.
fn refuse_unread(req: Request) {
    std::mem::forget(req.upgrade("none", err(413, "body too large")));
}

impl Http {
    fn check_access(&self, req: &Request, origin: Option<&str>, allowed_origin: Option<&str>) -> Option<Resp> {
        let host_ok = header(req, "Host").is_some_and(|h| self.allowed_hosts.contains(&h.to_ascii_lowercase()));
        let api = req.url().starts_with("/api/");
        // A page on another site can issue GETs that carry no Origin (<img>, no-cors
        // fetch). It cannot read the answer, but the request would still open a
        // stream or spawn tmux, so trust the browser's own label for it. Peer
        // dashboards use CORS and are admitted by Origin; curl sends neither header.
        let foreign_fetch = api
            && allowed_origin.is_none()
            && header(req, "Sec-Fetch-Site").is_some_and(|site| !matches!(site, "same-origin" | "none"));
        let sandbox_view = req.method() == &Method::Get
            && (req.url().starts_with("/view/") || req.url().starts_with("/ext/"))
            && origin == Some("null");
        if !host_ok {
            Some(err(421, "host not allowed"))
        } else if origin.is_some() && allowed_origin.is_none() && !sandbox_view {
            Some(err(403, "origin not allowed"))
        } else if foreign_fetch {
            Some(err(403, "cross-site request"))
        } else {
            None
        }
    }

    fn peer_refusal(&self, req: &Request) -> Option<&'static str> {
        self.access.refusal(
            req.remote_addr().copied(),
            header(req, "Tailscale-User-Login"),
            header(req, "X-Forwarded-For"),
        )
    }

    pub(super) fn try_respond_file(
        &self,
        req: &Request,
        allowed_origin: Option<&str>,
    ) -> Option<Response<std::fs::File>> {
        if req.method() != &Method::Get || req.url().split('?').next() != Some("/api/file") {
            return None;
        }
        let mut resp = self.try_stream_binary_file(req.url())?;
        if let Some(o) = allowed_origin {
            add_cors_headers(&mut resp, o);
        }
        add_security_headers(&mut resp, false);
        Some(resp)
    }

    fn finalize_resp(resp: &mut Resp, path: &str, allowed_origin: Option<&str>) {
        let is_sandbox = path.starts_with("/view/") || path.starts_with("/ext/");
        if let Some(o) = allowed_origin {
            add_cors_headers(resp, o);
        } else if path.starts_with("/ext/") || (is_sandbox && super::files_api::readable_by_page(resp)) {
            add_header(resp, "Access-Control-Allow-Origin", "*");
        }
        if is_sandbox {
            add_header(resp, "Cache-Control", "no-store");
        } else {
            let immutable = resp.status_code().0 == 200
                && (path.starts_with("/assets/") || matches!(path, GHOSTTY_JS | GHOSTTY_EXT | GHOSTTY_WASM));
            add_security_headers(resp, immutable);
        }
    }

    /// The origin the answer may be read from, and why there will be none, if there won't.
    pub(super) fn admit(&self, req: &Request) -> (Option<String>, Option<Resp>) {
        let origin = header(req, "Origin").map(str::to_string);
        let allowed_origin = origin
            .as_ref()
            .filter(|o| self.allowed_origins.contains(&o.to_ascii_lowercase()))
            .cloned();
        let refusal = self
            .peer_refusal(req)
            .map(|reason| err(403, reason))
            .or_else(|| self.check_access(req, origin.as_deref(), allowed_origin.as_deref()));
        (allowed_origin, refusal)
    }

    /// The whole answer to a request that needs neither a live stream nor a file handle.
    pub(super) fn answer(&self, req: &mut Request, allowed_origin: Option<&str>, refusal: Option<Resp>) -> Resp {
        let mut resp = refusal.unwrap_or_else(|| self.route(req));
        let path = req.url().split('?').next().unwrap_or("");
        Self::finalize_resp(&mut resp, path, allowed_origin);
        if crate::gzip::accepted(req) {
            resp = gzip_text(resp);
        }
        resp
    }

    pub(super) fn handle(&self, mut req: Request) {
        if oversized(&req) {
            refuse_unread(req);
            return;
        }
        let (allowed_origin, refusal) = self.admit(&req);
        if refusal.is_none() && req.method() == &Method::Get {
            match req.url().split('?').next() {
                Some("/api/live") => return self.start_live(req, allowed_origin),
                Some("/api/sessions/live") => return self.start_feed(req, allowed_origin),
                _ => {}
            }
        }
        if refusal.is_none()
            && let Some(file_resp) = self.try_respond_file(&req, allowed_origin.as_deref())
        {
            let _ = req.respond(file_resp);
            return;
        }
        let resp = self.answer(&mut req, allowed_origin.as_deref(), refusal);
        let _ = req.respond(resp);
    }

    fn start_live(&self, req: Request, origin: Option<String>) {
        match prepare_live(req.url()) {
            Ok((target, slot)) => {
                let asked = query(req.url());
                let manner = live::Manner::asked(asked.get("pace").map(String::as_str), asked.contains_key("lines"));
                // Long-lived responses must never occupy the regular API worker.
                if let Err(e) = std::thread::Builder::new()
                    .name("screen-live".into())
                    .spawn(move || live::serve(req, origin, target, manner, slot))
                {
                    eprintln!("overlord: live worker: {e}");
                }
            }
            Err(response) => refuse_stream(req, origin.as_deref(), response),
        }
    }

    fn start_feed(&self, req: Request, origin: Option<String>) {
        match self.feed.admit(Asked::parse(req.url())) {
            // The feed's own thread writes to it from here on.
            Ok(asked) => self.feed.join(asked, live::Sse::open(req, origin)),
            Err(response) => refuse_stream(req, origin.as_deref(), response),
        }
    }

    fn route(&self, req: &mut Request) -> Resp {
        let url = req.url().to_string();
        let path = url.split('?').next().unwrap_or("");
        match req.method() {
            Method::Options => Response::from_data(Vec::new()).with_status_code(204),
            Method::Get => self.route_get(path, &url, req),
            Method::Post => self.route_post(path, req),
            _ => err(404, "not found"),
        }
    }

    fn route_get(&self, path: &str, url: &str, req: &Request) -> Resp {
        if let Some(resp) = serve_web_asset(path).or_else(|| serve_static(path)) {
            return resp;
        }
        match path {
            "/api/file" => self.api_file(url),
            "/api/git-status" => self.api_git_status(url),
            "/api/git-diff" => self.api_git_diff(url),
            "/api/files" => self.api_files(url),
            "/api/push/vapid" => json_resp(200, &json!({ "publicKey": crate::push::public_key() })),
            "/api/peers" => self.api_peers(),
            "/api/tailnet" => match self.tailnet() {
                Ok(v) => json_resp(200, &v),
                Err(e) => err(500, &e),
            },
            "/api/metrics" => self.api_metrics(url),
            "/api/capabilities" => self.api_capabilities(),
            "/api/transcribe/speaker" => self.api_transcribe_speaker_status(),
            "/api/transcribe/speaker/sample" => self.api_transcribe_speaker_sample(url),
            "/api/quotas" => self.api_quotas(url),
            "/api/settings" => json_resp(200, &json!(crate::settings::get())),
            "/api/sessions" => self.api_sessions_get(req, url),
            "/api/sessions/keep" => self.api_sessions_keep(url),
            "/api/screen" => self.api_screen(url),
            p if p.starts_with("/view/") => self.serve_view(p),
            p if p.starts_with("/ext/") => self.serve_ext(p),
            _ => err(404, "not found"),
        }
    }

    fn route_post(&self, path: &str, req: &mut Request) -> Resp {
        if shows_user_presence(path, header(req, "Origin").is_some()) {
            crate::push::note_client_active(0);
        }
        match path {
            "/api/file" => self.api_file_write(req),
            "/api/push/subscribe" => self.api_push_subscribe(req),
            "/api/push/unsubscribe" => self.api_push_unsubscribe(req),
            "/api/push/test" => self.api_push_test(req),
            "/api/quota-cache" => self.api_quota_cache(req),
            "/api/ext/reload" => self.api_ext_reload(req),
            "/api/ext/config" => self.api_ext_config(req),
            "/api/transcribe" => self.api_transcribe(req),
            p if p.starts_with("/api/transcribe/") => self.api_transcribe_stream(p, req),
            "/api/settings" => self.api_settings_post(req),
            "/api/seen" => self.api_seen(req),
            "/api/pointer" => self.api_pointer(req),
            "/api/viewport" => self.api_viewport(req),
            "/api/terminal-create" => self.api_terminal_create(req),
            "/api/pane-move" => self.api_pane_move(req),
            "/api/keys" => self.api_keys(req),
            "/api/image" => super::images::api_image(req),
            _ => err(404, "not found"),
        }
    }

    fn api_peers(&self) -> Resp {
        let peers: Vec<Value> = self
            .cfg
            .peers
            .iter()
            .map(|(n, u)| json!({"name": n, "url": u}))
            .collect();
        json_resp(200, &json!({ "self": self.cfg.name, "peers": peers }))
    }

    fn api_metrics(&self, url: &str) -> Resp {
        crate::metrics::touch();
        let since = query(url).get("since").and_then(|v| v.parse().ok()).unwrap_or(0);
        json_resp(200, &crate::metrics::since(since))
    }

    fn api_quotas(&self, url: &str) -> Resp {
        if !is_watcher(&query(url)) {
            crate::quota::touch();
        }
        json_resp(200, &lock(&self.quotas))
    }

    fn api_sessions_get(&self, req: &Request, url: &str) -> Resp {
        let q = query(url);
        if q.contains_key("active") {
            crate::push::note_client_active(q.get("idle").and_then(|v| v.parse().ok()).unwrap_or(0));
        }
        let client_tag = q
            .get("etag")
            .map(String::as_str)
            .or_else(|| header(req, "If-None-Match"));
        self.api_sessions(!is_watcher(&q), client_tag)
    }

    fn api_push_subscribe(&self, req: &mut Request) -> Resp {
        with_mutation(
            req,
            8 * 1024,
            |sub: crate::push::Subscription| match crate::push::subscribe(sub) {
                Ok(()) => json_resp(200, &json!({ "ok": true })),
                Err(e) => err(400, &e),
            },
        )
    }

    fn api_push_unsubscribe(&self, req: &mut Request) -> Resp {
        with_mutation(req, 4 * 1024, |body: UnsubReq| {
            crate::push::unsubscribe(&body.endpoint);
            json_resp(200, &json!({ "ok": true }))
        })
    }

    fn api_push_test(&self, req: &mut Request) -> Resp {
        with_mutation(req, 1024, |_: Value| {
            let sent = crate::push::send_all(
                "Overlord",
                &format!("Push notifications active on {}", self.cfg.name),
                "/",
                "overlord:test",
            );
            json_resp(200, &json!({ "ok": true, "sent": sent }))
        })
    }

    pub(super) fn local_session_values(&self) -> Vec<Value> {
        let sessions = self.cached_scan();
        let settling = lock(&self.idle_settle).update(&sessions, Instant::now());
        let (list, changed) = {
            let mut seen = lock(&self.seen);
            let changed = sync_seen(&mut seen, &sessions);
            let list: Vec<Value> = sessions.iter().map(|s| session_json(s, &seen, &settling)).collect();
            (list, changed)
        };
        if changed {
            save_seen(&self.seen);
        }
        list
    }

    fn api_settings_post(&self, req: &mut Request) -> Resp {
        with_mutation(req, 16 * 1024, |body: crate::settings::Settings| {
            let saved = crate::settings::update(body);
            json_resp(200, &json!(saved))
        })
    }

    fn api_quota_cache(&self, req: &mut Request) -> Resp {
        with_mutation(req, 256 * 1024, |value: Value| {
            if value["accounts"].as_array().is_none_or(|a| a.len() > 32) {
                return err(400, "bad accounts");
            }
            crate::quota::remember(&self.quotas, &value);
            json_resp(200, &json!({"ok": true}))
        })
    }

    fn api_sessions(&self, touch_quota: bool, client_tag: Option<&str>) -> Resp {
        if touch_quota {
            crate::quota::touch();
        }
        let list = self.local_session_values();
        let tag = serde_json::to_vec(&list)
            .map(|b| crate::files::etag(&b))
            .unwrap_or_default();
        if !tag.is_empty() && client_tag == Some(tag.as_str()) {
            return with_headers(
                Response::from_data(Vec::new()).with_status_code(304),
                &[("ETag", tag.as_str()), ("Access-Control-Expose-Headers", "ETag")],
            );
        }
        let body = json!({ "host": self.cfg.name, "now": crate::now_ms(), "sessions": list });
        with_headers(
            json_resp(200, &body),
            &[("ETag", tag.as_str()), ("Access-Control-Expose-Headers", "ETag")],
        )
    }

    fn mark_seen(&self, pane: String, session: &Session, sessions: &[Session]) -> bool {
        let mut seen = lock(&self.seen);
        let mut changed = sync_seen(&mut seen, sessions);
        if let Some(fp) = stop_fingerprint(session)
            && seen.get(&pane) != Some(&fp)
        {
            seen.insert(pane, fp);
            changed = true;
        }
        changed
    }

    fn api_seen(&self, req: &mut Request) -> Resp {
        with_mutation(req, 1024, |req_body: SeenReq| {
            if !live::valid_id(&req_body.pane, '%') {
                return err(400, "invalid pane");
            }
            let mut sessions = self.cached_scan();
            let stale = sessions
                .iter()
                .find(|s| s.pane.id == req_body.pane)
                .is_none_or(|s| stop_fingerprint(s).is_none());
            if stale {
                self.invalidate_scan();
                sessions = self.cached_scan();
            }
            let Some(session) = sessions.iter().find(|s| s.pane.id == req_body.pane) else {
                return err(404, "unknown pane");
            };
            if self.mark_seen(req_body.pane, session, &sessions) {
                save_seen(&self.seen);
            }
            json_resp(200, &json!({ "ok": true }))
        })
    }

    fn api_screen(&self, url: &str) -> Resp {
        let q = query(url);
        let Some(pane) = q.get("pane") else {
            return err(400, "pane required");
        };
        if !self.is_known_pane(pane) {
            return err(404, "unknown pane");
        }
        let lines = q.get("lines").and_then(|l| l.parse().ok()).unwrap_or(60usize).min(2000);
        let ansi = q.get("ansi").is_some_and(|v| v == "1");
        match tmux::capture(pane, lines, ansi) {
            Ok(sc) => json_resp(
                200,
                &json!({ "pane": pane, "text": sc.text, "width": sc.width, "height": sc.height, "mouse": sc.mouse, "mode": sc.mode, "cursor": sc.cursor, "ansi": ansi }),
            ),
            Err(e) => err(500, &e),
        }
    }

    fn api_pointer(&self, req: &mut Request) -> Resp {
        with_mutation(
            req,
            4096,
            |gesture: crate::pointer::Gesture| match crate::pointer::send(gesture) {
                Ok(()) => json_resp(200, &json!({"ok": true})),
                Err(e) if e == "terminal size changed; retry gesture" => {
                    json_resp(409, &json!({"error":e,"code":"stale_geometry"}))
                }
                Err(e) => err(409, &e),
            },
        )
    }

    fn api_viewport(&self, req: &mut Request) -> Resp {
        with_mutation(
            req,
            4096,
            |size: crate::viewport::Resize| match crate::viewport::resize(size) {
                Ok(size) => json_resp(200, &json!({"ok": true, "size": size})),
                Err(e) => err(409, &e),
            },
        )
    }

    fn api_terminal_create(&self, req: &mut Request) -> Resp {
        with_mutation(
            req,
            8192,
            |options: crate::viewport::Create| match crate::viewport::create(options) {
                Ok(pane) => {
                    self.invalidate_scan();
                    json_resp(200, &json!({"pane": pane}))
                }
                Err(e) => err(409, &e),
            },
        )
    }

    fn api_pane_move(&self, req: &mut Request) -> Resp {
        with_mutation(req, 4096, |m: MoveReq| {
            if let Err(resp) = validate_pane_move(&m) {
                return resp;
            }
            match crate::viewport::move_pane(&m.source, &m.target, &m.mode) {
                Ok(()) => {
                    self.invalidate_scan();
                    json_resp(200, &json!({"ok": true}))
                }
                Err(e) => {
                    eprintln!("overlord: pane-move {} -> {} ({}): {e}", m.source, m.target, m.mode);
                    err(409, &e)
                }
            }
        })
    }
}
