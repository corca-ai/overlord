//! File preview/write and project git/file-listing HTTP handlers.

use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use tiny_http::{Request, Response};

use super::Http;
use super::http_util::{Resp, err, json_resp, percent_decode, query, with_headers, with_mutation};
use super::scan::requested_panes;
use crate::procs;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteReq {
    pane: String,
    path: String,
    content: String,
    #[serde(default)]
    expected_etag: Option<String>,
    #[serde(default)]
    force: bool,
}

fn pane_cwd(pane_id: &str) -> Result<String, Resp> {
    let Some(pane) = requested_panes(&[pane_id]).pop() else {
        return Err(err(404, "unknown pane"));
    };
    let pid = procs::find_agent(pane.pid, 3).map_or(pane.pid, |(pid, _)| pid);
    Ok(procs::cwd(pid).unwrap_or(pane.path))
}

fn locate_pane_file(pane_id: &str, name: &str) -> Result<Option<crate::files::Found>, Resp> {
    let cwd = pane_cwd(pane_id)?;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    Ok(crate::files::locate(std::path::Path::new(&cwd), home.as_deref(), name))
}

fn file_meta_resp(found: &Option<crate::files::Found>, view_token: &str) -> Resp {
    json_resp(
        200,
        &match found {
            Some(f) => {
                json!({ "exists": true, "path": f.path.to_string_lossy(), "size": f.size, "kind": f.kind.name, "mime": f.kind.mime, "previewable": f.previewable(), "view_token": view_token })
            }
            None => json!({ "exists": false }),
        },
    )
}

fn file_bytes_resp(found: &crate::files::Found) -> Resp {
    match crate::files::read(found) {
        Ok(Some(bytes)) => {
            let tag = crate::files::etag(&bytes);
            // An SVG opened directly is a document: it gets no scripts and no origin.
            with_headers(
                Response::from_data(bytes),
                &[
                    ("Content-Type", found.kind.mime),
                    ("ETag", &tag),
                    ("Access-Control-Expose-Headers", "ETag"),
                    ("X-Content-Type-Options", "nosniff"),
                    (
                        "Content-Security-Policy",
                        "sandbox; default-src 'none'; style-src 'unsafe-inline'",
                    ),
                ],
            )
        }
        Ok(None) => err(413, "file too large to preview"),
        Err(e) => err(
            if e.kind() == std::io::ErrorKind::NotFound {
                404
            } else {
                500
            },
            &e.to_string(),
        ),
    }
}

fn view_mime(path: &std::path::Path, fallback: &'static str) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs" | "cjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("xml") => "application/xml; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => fallback,
    }
}

enum ViewRoute {
    Ok(String, String),
    Forbidden,
    Invalid,
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn parse_view_route(path: &str, expected_token: &str) -> ViewRoute {
    let Some(rest) = path.strip_prefix("/view/") else {
        return ViewRoute::Invalid;
    };
    let Some((token, rest)) = rest.split_once('/') else {
        return ViewRoute::Forbidden;
    };
    if expected_token.is_empty() || !constant_time_eq(token, expected_token) {
        return ViewRoute::Forbidden;
    }
    let Some((raw_pane, raw_file)) = rest.split_once('/') else {
        return ViewRoute::Invalid;
    };
    if raw_pane.is_empty() || raw_file.is_empty() {
        return ViewRoute::Invalid;
    }
    let decode_seg = |s: &str| percent_decode(&s.replace('+', "%2B"));
    let pane = if raw_pane.starts_with('%') {
        decode_seg(raw_pane)
    } else {
        format!("%{}", decode_seg(raw_pane))
    };
    let abs = format!("/{}", raw_file.split('/').map(decode_seg).collect::<Vec<_>>().join("/"));
    ViewRoute::Ok(pane, abs)
}

const SANDBOX_STORAGE_SHIM: &str = concat!(
    "<script>(()=>{const m=()=>{const s=new Map();return{",
    "getItem:k=>s.has(String(k))?s.get(String(k)):null,",
    "setItem:(k,v)=>{s.set(String(k),String(v));},",
    "removeItem:k=>{s.delete(String(k));},",
    "clear:()=>{s.clear();},",
    "key:i=>[...s.keys()][i]??null,",
    "get length(){return s.size;}};};",
    "for(const k of['localStorage','sessionStorage']){",
    "try{void window[k];}catch{Object.defineProperty(window,k,{value:m(),configurable:true});}",
    "}",
    "if(parent!==window){let last=false,lastY=-1,raf=0,curY=0;",
    "const send=()=>{raf=0;const h=curY>8,y=Math.round(curY);if(h!==last||Math.abs(y-lastY)>=4){last=h;lastY=y;parent.postMessage({overlordScroll:h,overlordScrollY:y},'*');}};",
    "addEventListener('scroll',e=>{const t=e.target;",
    "curY=t===document||t===window?scrollY:(t&&typeof t.scrollTop==='number'?t.scrollTop:scrollY);",
    "if(!raf)raf=requestAnimationFrame(send);},{capture:true,passive:true});",
    "addEventListener('message',e=>{const d=e.data;if(d&&typeof d==='object'&&typeof d.overlordRestoreScroll==='number'){const y=d.overlordRestoreScroll;scrollTo({top:y,left:0,behavior:'instant'});last=y>8;lastY=Math.round(y);requestAnimationFrame(()=>{scrollTo({top:y,left:0,behavior:'instant'});parent.postMessage({overlordScrollRestored:true},'*');});}});",
    "let on=false,cur=null,box=null,tip=null;",
    "const esc=s=>CSS&&CSS.escape?CSS.escape(s):s.replace(/[^a-zA-Z0-9_-]/g,'\\\\$&');",
    "const seg=el=>{const t=el.tagName.toLowerCase();if(el.id)return'#'+esc(el.id);",
    "const cls=[...el.classList].filter(Boolean).slice(0,2).map(c=>'.'+esc(c)).join('');",
    "let s=t+cls;const p=el.parentElement;if(!p)return s;",
    "const sib=[...p.children].filter(c=>c.tagName===el.tagName);",
    "return sib.length>1?s+':nth-of-type('+(sib.indexOf(el)+1)+')':s;};",
    "const sel=el=>{const parts=[];let n=el;while(n&&n.nodeType===1&&n!==document.body&&n!==document.documentElement&&parts.length<5){const p=seg(n);parts.unshift(p);if(p.startsWith('#'))break;n=n.parentElement;}return parts.join(' > ')||el.tagName.toLowerCase();};",
    "const place=el=>{if(!box||!tip||!el)return;const r=el.getBoundingClientRect();",
    "box.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;box-sizing:border-box;border:2px solid #5b9cf6;background:rgba(91,156,246,0.16);border-radius:3px;left:'+r.left+'px;top:'+r.top+'px;width:'+r.width+'px;height:'+r.height+'px';",
    "tip.textContent=seg(el);const top=r.top>26?r.top-24:Math.min(innerHeight-24,r.bottom+4);",
    "tip.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;padding:2px 6px;border-radius:4px;background:#161b24;color:#e6edf3;border:1px solid #5b9cf6;font:600 11px/1.3 ui-monospace,monospace;white-space:nowrap;max-width:80vw;overflow:hidden;text-overflow:ellipsis;left:'+Math.max(4,Math.min(innerWidth-160,r.left))+'px;top:'+top+'px';};",
    "const stop=()=>{if(!on)return;on=false;cur=null;document.documentElement.style.cursor='';box&&box.remove();tip&&tip.remove();box=tip=null;};",
    "const start=()=>{if(on)return;on=true;document.documentElement.style.cursor='crosshair';box=document.createElement('div');tip=document.createElement('div');document.documentElement.append(box,tip);};",
    "addEventListener('pointermove',e=>{if(!on)return;const t=e.target;if(t instanceof Element&&t!==box&&t!==tip){cur=t;place(t);}},true);",
    "addEventListener('scroll',()=>{if(on&&cur)place(cur);},{capture:true,passive:true});",
    "addEventListener('click',e=>{if(!on)return;e.preventDefault();e.stopPropagation();e.stopImmediatePropagation();",
    "const t=e.target instanceof Element?e.target:cur;stop();if(!t)return;",
    "const text=(t instanceof HTMLElement?t.innerText:t.textContent)||'';",
    "parent.postMessage({overlordInspectPick:{selector:sel(t),tag:t.tagName.toLowerCase(),text:text.slice(0,200)}},'*');},true);",
    "addEventListener('keydown',e=>{if(e.metaKey&&e.shiftKey&&!e.ctrlKey&&!e.altKey&&e.key.toLowerCase()==='i'){e.preventDefault();e.stopPropagation();parent.postMessage({overlordInspectToggle:true},'*');return;}",
    "if(on&&e.key==='Escape'){e.preventDefault();e.stopPropagation();stop();parent.postMessage({overlordInspect:false},'*');}},true);",
    "addEventListener('message',e=>{const d=e.data;if(d&&typeof d==='object'&&typeof d.overlordInspect==='boolean'){if(d.overlordInspect)start();else stop();}});}",
    "})();</script>"
);

fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (i, byte) in tag.bytes().enumerate() {
        match (quote, byte) {
            (None, b'>') => return Some(i + 1),
            (None, b'\'' | b'"') => quote = Some(byte),
            (Some(q), b) if q == b => quote = None,
            _ => {}
        }
    }
    None
}

// Only inspect the document prologue. A literal "<head>" inside a script or
// comment is not an insertion point. Preserve the doctype when head is implicit.
fn shim_position(html: &str) -> usize {
    let mut rest = html.trim_start_matches('\u{feff}');
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let pos = html.len() - rest.len();
        if let Some(comment) = rest.strip_prefix("<!--") {
            let Some((_, after)) = comment.split_once("-->") else {
                return pos;
            };
            rest = after;
            continue;
        }
        let name = rest
            .split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))
            .next()
            .unwrap_or_default();
        let head = name.eq_ignore_ascii_case("<head");
        if !head && !name.eq_ignore_ascii_case("<html") && !name.eq_ignore_ascii_case("<!doctype") {
            return pos;
        }
        let Some(end) = tag_end(rest) else { return pos };
        if head {
            return pos + end;
        }
        rest = &rest[end..];
    }
}

fn inject_storage_shim(bytes: Vec<u8>) -> Vec<u8> {
    let mut html = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => return e.into_bytes(),
    };
    let pos = shim_position(&html);
    html.reserve_exact(SANDBOX_STORAGE_SHIM.len());
    html.insert_str(pos, SANDBOX_STORAGE_SHIM);
    html.into_bytes()
}

/// The page's own script knows the address of every file it may load, so it must not be able
/// to read one and pass it on: `connect-src` stops `fetch`, and `readable_by_page` the rest.
fn view_csp(mime: &str, frame_ancestors: &str) -> Option<String> {
    if mime.starts_with("text/html") {
        Some(format!(
            "sandbox allow-scripts allow-forms allow-popups allow-downloads; connect-src 'none'; frame-ancestors 'self' {frame_ancestors}"
        ))
    } else if mime == "image/svg+xml" || mime.starts_with("application/xml") || mime.starts_with("text/xml") {
        Some("sandbox; default-src 'none'; style-src 'unsafe-inline'".into())
    } else {
        None
    }
}

/// Whether a sandboxed page may be let to read a `/view/` answer. Module scripts and
/// `crossorigin` stylesheets load only so; an image would give its pixels to a canvas.
pub(super) fn readable_by_page(resp: &Resp) -> bool {
    let kind = resp.headers().iter().find(|h| h.field.equiv("Content-Type"));
    kind.is_some_and(|h| {
        let mime = h.value.as_str();
        mime.starts_with("text/javascript") || mime.starts_with("text/css")
    })
}

fn view_bytes_resp(found: &crate::files::Found, frame_ancestors: &str) -> Resp {
    let mut bytes = match crate::files::read(found) {
        Ok(Some(b)) => b,
        Ok(None) => return err(413, "file too large to preview"),
        Err(e) => {
            let status = if e.kind() == std::io::ErrorKind::NotFound {
                404
            } else {
                500
            };
            return err(status, &e.to_string());
        }
    };
    let mut mime = view_mime(&found.path, found.kind.mime);
    if std::str::from_utf8(&bytes).is_err() {
        // In another encoding, which the document names itself.
        mime = mime.trim_end_matches("; charset=utf-8");
    }
    let csp = view_csp(mime, frame_ancestors);
    let mut headers = vec![("Content-Type", mime), ("X-Content-Type-Options", "nosniff")];
    if mime.starts_with("text/html") {
        bytes = inject_storage_shim(bytes);
    }
    if let Some(ref policy) = csp {
        headers.push(("Content-Security-Policy", policy));
    }
    with_headers(Response::from_data(bytes), &headers)
}

impl Http {
    pub(super) fn serve_view(&self, path: &str) -> Resp {
        let (pane, abs) = match parse_view_route(path, &self.view_token) {
            ViewRoute::Ok(pane, abs) => (pane, abs),
            ViewRoute::Forbidden => return err(403, "invalid view token"),
            ViewRoute::Invalid => return err(400, "invalid view path"),
        };
        let found = match locate_pane_file(&pane, &abs) {
            Ok(Some(f)) => f,
            Ok(None) => return err(404, "no such file"),
            Err(r) => return r,
        };
        let ancestors = self.allowed_origins.iter().cloned().collect::<Vec<_>>().join(" ");
        view_bytes_resp(&found, &ancestors)
    }

    pub(super) fn try_stream_binary_file(&self, url: &str) -> Option<Response<std::fs::File>> {
        let q = query(url);
        if q.contains_key("meta") {
            return None;
        }
        let name = q.get("path")?;
        let found = match q.get("pane") {
            Some(pane) => locate_pane_file(pane, name).ok().flatten()?,
            None => crate::files::locate_absolute(name)?,
        };
        if !matches!(found.kind.name, "image" | "pdf") || !found.previewable() {
            return None;
        }
        let file = std::fs::File::open(&found.path).ok()?;
        let size = file.metadata().ok().map(|m| m.len())?;
        if size > found.kind.limit {
            return None;
        }
        Some(with_headers(
            Response::from_file(file),
            &[
                ("Content-Type", found.kind.mime),
                ("X-Content-Type-Options", "nosniff"),
                (
                    "Content-Security-Policy",
                    "sandbox; default-src 'none'; style-src 'unsafe-inline'",
                ),
            ],
        ))
    }

    pub(super) fn api_file(&self, url: &str) -> Resp {
        let q = query(url);
        let Some(name) = q.get("path") else {
            return err(400, "path required");
        };
        // Without a pane there is no directory to resolve against: only an absolute path names a file.
        let found = match q.get("pane") {
            Some(pane) => match locate_pane_file(pane, name) {
                Ok(f) => f,
                Err(r) => return r,
            },
            None => crate::files::locate_absolute(name),
        };
        if q.contains_key("meta") {
            return file_meta_resp(&found, &self.view_token);
        }
        match found {
            Some(f) => file_bytes_resp(&f),
            None => err(404, "no such file"),
        }
    }

    pub(super) fn api_file_write(&self, req: &mut Request) -> Resp {
        // As JSON a text can be several times as long as the file it becomes.
        with_mutation(req, 8 * 1024 * 1024, |body: WriteReq| {
            let found = match locate_pane_file(&body.pane, &body.path) {
                Ok(Some(f)) => f,
                Ok(None) => return err(404, "no such file"),
                Err(r) => return r,
            };
            match crate::files::write(&found, &body.content, body.expected_etag.as_deref(), body.force) {
                Ok((size, etag)) => json_resp(200, &json!({ "ok": true, "size": size, "etag": etag })),
                Err(crate::files::WriteError::Conflict(etag)) => json_resp(
                    409,
                    &json!({ "error": "file changed on disk", "conflict": true, "etag": etag }),
                ),
                Err(crate::files::WriteError::TooLarge) => err(413, "file too large to save"),
                Err(crate::files::WriteError::Invalid(e)) => err(400, &e),
            }
        })
    }

    fn pane_query_cwd(&self, url: &str) -> Result<(HashMap<String, String>, PathBuf), Resp> {
        let q = query(url);
        let Some(pane) = q.get("pane") else {
            return Err(err(400, "pane required"));
        };
        let cwd = pane_cwd(pane)?;
        Ok((q, PathBuf::from(cwd)))
    }

    pub(super) fn api_git_status(&self, url: &str) -> Resp {
        match self.pane_query_cwd(url) {
            Ok((_, cwd)) => json_resp(200, &crate::project::git_status(&cwd)),
            Err(r) => r,
        }
    }

    pub(super) fn api_git_diff(&self, url: &str) -> Resp {
        let (q, cwd) = match self.pane_query_cwd(url) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let Some(path) = q.get("path") else {
            return err(400, "pane and path required");
        };
        let since = q.get("since").and_then(|s| s.parse::<u64>().ok());
        let from_root = q.get("root").is_some_and(|v| v == "1");
        crate::project::git_diff(&cwd, path, since, from_root).map_or_else(|e| err(400, &e), |v| json_resp(200, &v))
    }

    pub(super) fn api_files(&self, url: &str) -> Resp {
        let (q, cwd) = match self.pane_query_cwd(url) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let dir = q.get("dir").map_or("", String::as_str);
        let search = q.get("q").map_or("", String::as_str);
        crate::project::list_files(&cwd, dir, search).map_or_else(|e| err(400, &e), |v| json_resp(200, &v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_shim_uses_the_head_tag_and_keeps_attributes_intact() {
        for (html, prefix) in [
            ("<header>title</header>", ""),
            ("<!doctype html><html><header>title", "<!doctype html><html>"),
            ("<!-- <head> --><head>body", "<!-- <head> --><head>"),
            ("<script>let tag = '<head>'</script>", ""),
            ("<HEAD data-title='a>b'>body", "<HEAD data-title='a>b'>"),
            ("<html><Head>body", "<html><Head>"),
        ] {
            let actual = inject_storage_shim(html.as_bytes().to_vec());
            assert_eq!(
                String::from_utf8(actual).unwrap(),
                format!("{prefix}{SANDBOX_STORAGE_SHIM}{}", &html[prefix.len()..])
            );
        }
        assert_eq!(inject_storage_shim(vec![255]), vec![255]);
    }

    #[test]
    fn view_route_requires_matching_capability_token() {
        let cap = "tok";
        assert!(matches!(
            parse_view_route(&format!("/view/{cap}/12/Users/alice/index.html"), cap),
            ViewRoute::Ok(ref pane, ref abs) if pane == "%12" && abs == "/Users/alice/index.html"
        ));
        assert!(matches!(
            parse_view_route("/view/12/Users/alice/index.html", cap),
            ViewRoute::Forbidden
        ));
        assert!(matches!(
            parse_view_route("/view/wrong/12/Users/alice/index.html", cap),
            ViewRoute::Forbidden
        ));
        assert!(matches!(
            parse_view_route(&format!("/view/{cap}/12/"), cap),
            ViewRoute::Invalid
        ));
    }
}
