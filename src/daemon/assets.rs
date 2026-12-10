//! Embedded web bundle, PWA manifest/service-worker, and vendored static assets.

use tiny_http::Response;

use tiny_http::{Method, Request};

use super::Http;
use super::http_util::{Resp, header, with_headers};

/// ghostty-web (Ghostty VT core as WASM, inlined in the bundle); vendored by scripts/vendor-ghostty.sh.
/// Versioned paths, so they are served as immutable.
pub(super) const GHOSTTY_JS: &str = "/vendor/ghostty-web-0.4.0/ghostty-web.js";
pub(super) const GHOSTTY_EXT: &str = "/vendor/ghostty-web-0.4.0/__vite-browser-external-2447137e.js";

include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));

/// Inconsolata under addresses that do not change with a build, for the board page on another
/// origin. Vite bundles the same files as `/assets/<name>-<hash>.woff2`; those bytes are served.
const FONT_ALIASES: [(&str, &str); 2] = [
    ("/vendor/inconsolata-3.5.1/Regular.woff2", "/assets/Regular-"),
    ("/vendor/inconsolata-3.5.1/Bold.woff2", "/assets/Bold-"),
];

pub(super) fn is_font_alias(path: &str) -> bool {
    FONT_ALIASES.iter().any(|(alias, _)| *alias == path)
}

pub(super) fn hashed_font(path: &str) -> Option<&'static str> {
    let (_, prefix) = FONT_ALIASES.iter().find(|(alias, _)| *alias == path)?;
    WEB_ASSETS
        .iter()
        .map(|(p, _, _)| *p)
        .find(|p| p.starts_with(prefix) && p.ends_with(".woff2"))
}

impl Http {
    /// The board's origin when this is a GET of a font alias that it sent: the one request
    /// whose answer another site may read. Nothing else is opened to the board.
    pub(super) fn board_font_origin(&self, req: &Request) -> Option<&str> {
        let board = self.board_origin.as_deref()?;
        let path = req.url().split('?').next().unwrap_or("");
        let sent = header(req, "Origin")?;
        (req.method() == &Method::Get && is_font_alias(path) && sent.eq_ignore_ascii_case(board)).then_some(board)
    }
}

const SW_JS: &str = r#"self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));
self.addEventListener('push', (e) => {
  let data = { title: 'Overlord', body: 'Agent update', url: '/', tag: 'overlord' };
  try { if (e.data) data = { ...data, ...e.data.json() }; } catch {}
  e.waitUntil(self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
    if (data.tag !== 'overlord:test' && list.some((c) => c.visibilityState === 'visible')) return;
    return self.registration.showNotification(data.title, {
      body: data.body,
      icon: '/icon-180.png',
      badge: '/icon-180.png',
      tag: data.tag || 'overlord',
      renotify: true,
      data: { url: data.url || '/' },
    });
  }));
});
self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  const target = (e.notification.data && e.notification.data.url) || '/';
  e.waitUntil(self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((list) => {
    for (const c of list) {
      if ('focus' in c) {
        return c.focus().then((focused) =>
          'navigate' in focused ? focused.navigate(target).catch(() => focused) : focused
        );
      }
    }
    return self.clients.openWindow(target);
  }));
});
"#;

const FAVICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="#0e1013"/><rect x="5" y="7" width="22" height="6.5" rx="3.25" fill="#f5a623"/><rect x="5" y="18.5" width="16" height="6.5" rx="3.25" fill="#4da3ff"/></svg>"##;

const MANIFEST: &str = r##"{
  "name": "Overlord",
  "short_name": "Overlord",
  "start_url": "/",
  "scope": "/",
  "display": "standalone",
  "background_color": "#0e1013",
  "theme_color": "#0e1013",
  "icons": [
    { "src": "/icon-180.png", "sizes": "180x180", "type": "image/png" },
    { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any maskable" }
  ]
}"##;

fn png(bytes: &'static [u8]) -> Resp {
    with_headers(Response::from_data(bytes.to_vec()), &[("Content-Type", "image/png")])
}

fn license(bytes: &'static [u8]) -> Resp {
    with_headers(
        Response::from_data(bytes.to_vec()),
        &[("Content-Type", "text/plain; charset=utf-8")],
    )
}

pub(super) fn serve_web_asset(path: &str) -> Option<Resp> {
    let target = if WEB_ASSETS.iter().any(|(p, _, _)| *p == path) {
        path
    } else if let Some(hashed) = hashed_font(path) {
        hashed
    } else if matches!(path, "/design/" | "/design.html") {
        "/design"
    } else if path.starts_with("/t/") || path.starts_with("/f/") {
        "/"
    } else {
        return None;
    };
    let (_, bytes, mime) = WEB_ASSETS.iter().find(|(p, _, _)| *p == target)?;
    Some(with_headers(
        Response::from_data(bytes.to_vec()),
        &[("Content-Type", *mime)],
    ))
}

fn serve_vendor(path: &str) -> Option<Resp> {
    match path {
        // The fonts themselves are bundled by Vite under /assets; only the
        // licenses that must accompany them keep fixed paths.
        "/vendor/noto-symbols2-e0186567/OFL.txt" => Some(license(include_bytes!(
            "../../web/vendor/noto-symbols2-e0186567/OFL.txt"
        ))),
        "/vendor/inconsolata-3.5.1/OFL.txt" => {
            Some(license(include_bytes!("../../web/vendor/inconsolata-3.5.1/OFL.txt")))
        }
        "/vendor/ghostty-web-0.4.0/LICENSE" => {
            Some(license(include_bytes!("../../web/vendor/ghostty-web-0.4.0/LICENSE")))
        }
        GHOSTTY_JS => Some(with_headers(
            Response::from_data(include_bytes!("../../web/vendor/ghostty-web-0.4.0/ghostty-web.js.gz").to_vec()),
            &[
                ("Content-Type", "text/javascript; charset=utf-8"),
                ("Content-Encoding", "gzip"),
            ],
        )),
        GHOSTTY_EXT => Some(with_headers(
            Response::from_data(
                include_bytes!("../../web/vendor/ghostty-web-0.4.0/__vite-browser-external-2447137e.js").to_vec(),
            ),
            &[("Content-Type", "text/javascript; charset=utf-8")],
        )),
        _ => None,
    }
}

pub(super) fn serve_static(path: &str) -> Option<Resp> {
    match path {
        "/manifest.webmanifest" => Some(with_headers(
            Response::from_data(MANIFEST.as_bytes().to_vec()),
            &[("Content-Type", "application/manifest+json")],
        )),
        "/sw.js" => Some(with_headers(
            Response::from_data(SW_JS.as_bytes().to_vec()),
            &[
                ("Content-Type", "text/javascript; charset=utf-8"),
                ("Cache-Control", "no-cache"),
            ],
        )),
        "/favicon.svg" | "/favicon.ico" => Some(with_headers(
            Response::from_data(FAVICON_SVG.as_bytes().to_vec()),
            &[("Content-Type", "image/svg+xml")],
        )),
        "/icon-180.png" => Some(png(include_bytes!("../../web/icon-180.png"))),
        "/icon-512.png" => Some(png(include_bytes!("../../web/icon-512.png"))),
        _ => serve_vendor(path),
    }
}
