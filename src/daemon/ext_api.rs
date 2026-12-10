//! Extension HTTP endpoints: `/api/capabilities`, `/api/ext/reload`, `/api/ext/config`,
//! shared OKLCH `/ext/<key>/theme.css`, and CSP-sandboxed `/ext/<key>/<id>/...` previewer assets.

use std::collections::BTreeMap;
use std::io::Read;

use serde::Deserialize;
use serde_json::Value;
use tiny_http::{Request, Response};

use super::Http;
use super::http_util::{Resp, err, json_resp, with_headers, with_mutation};

const EXT_THEME_CSS: &str = ":root {
  --termbg: oklch(0.155 0.008 250);
  --bg: oklch(0.175 0.009 250);
  --row: oklch(0.205 0.011 250);
  --surface: oklch(0.24 0.013 250);
  --line: oklch(0.265 0.013 250);
  --line-strong: oklch(0.355 0.017 250);
  --fg: oklch(0.925 0.008 250);
  --fg-muted: oklch(0.79 0.01 250);
  --dim: oklch(0.62 0.013 250);
  --work: oklch(0.7 0.16 250);
  --need: oklch(0.79 0.16 75);
  --err: oklch(0.7 0.17 25);
  --mono: 'Inconsolata Nerd Font Mono', ui-monospace, SFMono-Regular, Menlo, monospace;
}
html, body { margin: 0; padding: 8px; background: var(--bg); color: var(--fg); font-family: var(--mono); font-size: 13px; }
";

const EXT_SVG_CSP: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtConfigReq {
    id: String,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    config: BTreeMap<String, Value>,
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

fn mime_for(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    }
}

/// `scope`: the extension's own directory as addressed, `<key>/<id>`.
fn ext_html_csp(allowed_origins: &std::collections::HashSet<String>, key: &str, scope: &str) -> String {
    let mut origins: Vec<&str> = allowed_origins.iter().map(String::as_str).collect();
    origins.sort_unstable();
    let ancestors = if origins.is_empty() {
        "'self'".to_string()
    } else {
        format!("'self' {}", origins.join(" "))
    };
    let theme: String = origins
        .iter()
        .map(|o| format!("{o}/ext/{key}/theme.css"))
        .collect::<Vec<_>>()
        .join(" ");
    let scoped: String = origins
        .iter()
        .map(|o| format!("{o}/ext/{scope}/"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "sandbox allow-scripts; default-src 'none'; style-src 'unsafe-inline' {theme} {scoped}; script-src 'unsafe-inline' {scoped}; img-src data: blob: {scoped}; font-src {scoped}; connect-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors {ancestors}"
    )
}

impl Http {
    pub(super) fn api_capabilities(&self) -> Resp {
        let mut caps = crate::ext::capabilities();
        if let Some(obj) = caps.as_object_mut() {
            obj.insert("voice".into(), Value::Bool(super::voice::voice_available()));
        }
        json_resp(200, &caps)
    }

    pub(super) fn api_ext_reload(&self, req: &mut Request) -> Resp {
        with_mutation(req, 1024, |_: Value| json_resp(200, &crate::ext::reload()))
    }

    pub(super) fn api_ext_config(&self, req: &mut Request) -> Resp {
        with_mutation(req, 16 * 1024, |body: ExtConfigReq| match crate::ext::update_extension(
            &body.id,
            body.enabled,
            body.config,
            body.secrets,
        ) {
            Ok(v) => json_resp(200, &v),
            Err(e) => err(400, &e),
        })
    }

    pub(super) fn serve_ext_theme() -> Resp {
        with_headers(
            Response::from_data(EXT_THEME_CSS.as_bytes().to_vec()),
            &[
                ("Content-Type", "text/css; charset=utf-8"),
                ("X-Content-Type-Options", "nosniff"),
            ],
        )
    }

    /// The policy of extension `id`'s documents: they load only from their own keyed directory.
    pub(super) fn ext_csp(&self, key: &str, id: &str) -> String {
        ext_html_csp(&self.allowed_origins, key, &format!("{key}/{id}"))
    }

    /// `rest`: `<id>/<asset path>`, what follows the key in an `/ext/` address.
    pub(super) fn serve_ext(&self, key: &str, rest: &str) -> Resp {
        let Some((id, rel)) = rest.split_once('/') else {
            return err(404, "not found");
        };
        let Some(mut file) = self.preview_caps.open_ext(key, id, std::path::Path::new(rel)) else {
            return err(404, "extension asset not found");
        };
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return err(404, "unreadable asset");
        }
        let mime = mime_for(std::path::Path::new(rel));
        let csp = if mime == "image/svg+xml" {
            EXT_SVG_CSP.to_string()
        } else {
            self.ext_csp(key, id)
        };
        with_headers(
            Response::from_data(bytes),
            &[
                ("Content-Type", mime),
                ("Content-Security-Policy", &csp),
                ("X-Content-Type-Options", "nosniff"),
            ],
        )
    }
}
