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

pub(super) fn add_header(resp: &mut Resp, name: &str, value: &str) {
    if let Ok(h) = Header::from_bytes(name, value) {
        resp.add_header(h);
    }
}

pub(super) fn with_headers(mut resp: Resp, headers: &[(&str, &str)]) -> Resp {
    for &(name, value) in headers {
        add_header(&mut resp, name, value);
    }
    resp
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

/// The JSON body of a state-changing request. The custom header forces a CORS
/// preflight for cross-origin callers; an oversized body is refused, not truncated.
fn mutation<T: serde::de::DeserializeOwned>(req: &mut Request, limit: usize) -> Result<T, Resp> {
    if header(req, "X-Overlord").is_none() {
        return Err(err(403, "missing x-overlord header"));
    }
    let mut body = Vec::new();
    if req.as_reader().take(limit as u64 + 1).read_to_end(&mut body).is_err() || body.len() > limit {
        return Err(err(400, "bad body"));
    }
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

pub(super) fn add_cors_headers(resp: &mut Resp, origin: &str) {
    for (k, v) in [
        ("Access-Control-Allow-Origin", origin),
        ("Access-Control-Allow-Methods", "GET, POST"),
        ("Access-Control-Allow-Headers", "content-type, x-overlord"),
        ("Access-Control-Max-Age", "600"),
        ("Vary", "Origin"),
    ] {
        add_header(resp, k, v);
    }
}

/// `OVERLORD_BOARD`: the address of the board page this dashboard belongs to, which the
/// dashboard links back to. Anything but a plain `http(s)` address is no board.
pub(super) fn board(setting: &str) -> Option<String> {
    let plain = |rest: &str| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~:/[]".contains(&b))
    };
    let setting = setting.trim();
    let rest = setting
        .strip_prefix("https://")
        .or_else(|| setting.strip_prefix("http://"))?;
    let slash = if setting.ends_with('/') { "" } else { "/" };
    (plain(rest) && !rest.starts_with('/')).then(|| format!("{setting}{slash}"))
}

/// The origin (`scheme://host[:port]`) of a board address, spelled as a browser sends it in
/// `Origin`: lower case, without the port its scheme implies.
pub(super) fn board_origin(board: &str) -> Option<String> {
    let (scheme, rest) = board.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let authority = rest.split('/').next()?.to_ascii_lowercase();
    let implied = if scheme == "https" { ":443" } else { ":80" };
    let host = authority.strip_suffix(implied).unwrap_or(&authority);
    (!host.is_empty()).then(|| format!("{scheme}://{host}"))
}

pub(super) fn configured_board() -> Option<String> {
    board(&std::env::var("OVERLORD_BOARD").unwrap_or_default())
}

pub(super) fn add_security_headers(resp: &mut Resp, immutable: bool) {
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
