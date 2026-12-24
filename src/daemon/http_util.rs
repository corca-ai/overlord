//! HTTP request parsing, response builders, and header helpers.

use std::collections::HashMap;
use std::io::Read;

use serde_json::{Value, json};
use tiny_http::{Header, Request, Response};

pub(super) type Resp = Response<std::io::Cursor<Vec<u8>>>;

pub(super) fn origin_of(url: &str) -> Option<(String, String)> {
    // returns (origin, host[:port])
    let (scheme, rest) = url.split_once("://")?;
    let hostport = rest.split('/').next()?.to_string();
    Some((format!("{scheme}://{hostport}"), hostport))
}

pub(super) fn header<'a>(req: &'a Request, name: &str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
}

pub(super) fn percent_decode(s: &str) -> String {
    // Exactly two hex digits: `from_str_radix` would also accept a sign ("%+5").
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (
            b[i],
            b.get(i + 1).copied().and_then(hex),
            b.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(high), Some(low)) => {
                out.push(high << 4 | low);
                i += 3;
            }
            (c, _, _) => {
                out.push(if c == b'+' { b' ' } else { c });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn query(url: &str) -> HashMap<String, String> {
    url.split_once('?')
        .map(|(_, q)| {
            q.split('&')
                .filter_map(|kv| kv.split_once('='))
                .map(|(k, v)| (percent_decode(k), percent_decode(v)))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn add_header<R: Read>(resp: &mut Response<R>, name: &str, value: &str) {
    if let Ok(h) = Header::from_bytes(name, value) {
        resp.add_header(h);
    }
}

pub(super) fn with_headers<R: Read>(mut resp: Response<R>, headers: &[(&str, &str)]) -> Response<R> {
    for &(name, value) in headers {
        add_header(&mut resp, name, value);
    }
    resp
}

/// Gzips text and JSON that is not compressed yet; the caller has checked the client takes it.
pub(super) fn gzip_text(resp: Resp) -> Resp {
    let value = |name: &'static str| resp.headers().iter().find(|h| h.field.equiv(name));
    let text = value("Content-Type").is_some_and(|h| {
        let mime = h.value.as_str();
        mime.starts_with("text/") || mime.starts_with("application/json")
    });
    if !text || value("Content-Encoding").is_some() {
        return resp;
    }
    let status = resp.status_code();
    let headers = resp.headers().to_vec();
    let body = resp.into_reader().into_inner();
    let packed = crate::gzip::whole(&body);
    let gzipped = packed.is_some();
    let mut out = Response::from_data(packed.unwrap_or(body)).with_status_code(status);
    for h in headers {
        out.add_header(h);
    }
    if gzipped {
        add_header(&mut out, "Content-Encoding", "gzip");
    }
    add_header(&mut out, "Vary", "Accept-Encoding");
    out
}

pub(super) fn json_resp(code: u16, v: &Value) -> Resp {
    with_headers(
        Response::from_data(v.to_string().into_bytes()).with_status_code(code),
        &[("Content-Type", "application/json")],
    )
}

pub(super) fn err(code: u16, m: &str) -> Resp {
    json_resp(code, &json!({ "error": m }))
}

/// The body of a state-changing request. The custom header forces a CORS preflight
/// for cross-origin callers; an oversized body is refused, not truncated.
pub(super) fn mutation_body(req: &mut Request, limit: usize) -> Result<Vec<u8>, Resp> {
    if header(req, "X-Overlord").is_none() {
        return Err(err(403, "missing x-overlord header"));
    }
    let mut body = Vec::new();
    if req.as_reader().take(limit as u64 + 1).read_to_end(&mut body).is_err() || body.len() > limit {
        return Err(err(400, "bad body"));
    }
    Ok(body)
}

fn mutation<T: serde::de::DeserializeOwned>(req: &mut Request, limit: usize) -> Result<T, Resp> {
    let body = mutation_body(req, limit)?;
    serde_json::from_slice(&body).map_err(|_| err(400, "bad json"))
}

pub(super) fn with_mutation<T: serde::de::DeserializeOwned>(
    req: &mut Request,
    limit: usize,
    f: impl FnOnce(T) -> Resp,
) -> Resp {
    match mutation(req, limit) {
        Ok(v) => f(v),
        Err(resp) => resp,
    }
}

pub(super) fn add_cors_headers<R: Read>(resp: &mut Response<R>, origin: &str) {
    for (k, v) in [
        ("Access-Control-Allow-Origin", origin),
        ("Access-Control-Allow-Methods", "GET, POST"),
        (
            "Access-Control-Allow-Headers",
            "content-type, x-overlord, if-none-match",
        ),
        ("Access-Control-Max-Age", "600"),
        ("Vary", "Origin"),
    ] {
        add_header(resp, k, v);
    }
}

pub(super) fn add_security_headers<R: Read>(resp: &mut Response<R>, immutable: bool) {
    let cc = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };
    add_header(resp, "Cache-Control", cc);
    // The dashboard types into agents: it must never run inside another site's frame.
    add_header(resp, "X-Frame-Options", "DENY");
    add_header(resp, "Content-Security-Policy", "frame-ancestors 'none'");
}
