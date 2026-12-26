//! Shared extraction and core validation of recent file paths and web URLs
//! mentioned in agent conversations and tool calls.

use overlord_core::RecentLink;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const MAX_RECENT_LINKS: usize = 32;
pub(crate) const MAX_TRACKED_LINKS: usize = 32;

const MAX_URL_LEN: usize = 2048;
const PATH_KEYS: &[&str] = &[
    "file_path",
    "path",
    "Path",
    "TargetFile",
    "target_file",
    "notebook_path",
];
const URL_KEYS: &[&str] = &["url", "Url"];

/// What `%XX` stands for. Anything else that begins with a percent sign is left as it is.
pub(crate) fn percent_bytes(s: &str) -> Vec<u8> {
    // Exactly two hex digits: `from_str_radix` would also accept a sign ("%+5").
    let hex = |c: Option<&u8>| c.and_then(|c| (*c as char).to_digit(16)).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if let (b'%', Some(high), Some(low)) = (b[i], hex(b.get(i + 1)), hex(b.get(i + 2))) {
            out.push(high << 4 | low);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    String::from_utf8(percent_bytes(s)).unwrap_or_else(|_| s.to_owned())
}

fn strip_line_and_fragment(raw: &str) -> &str {
    let s = raw.split('#').next().unwrap_or(raw);
    let s = s.split('?').next().unwrap_or(s);
    if let Some((head, tail)) = s.rsplit_once(':')
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        if let Some((head2, mid)) = head.rsplit_once(':')
            && !mid.is_empty()
            && mid.bytes().all(|b| b.is_ascii_digit())
        {
            return head2;
        }
        return head;
    }
    s
}

fn trim_unbalanced_closers(raw: &str) -> &str {
    let (mut parens, mut brackets) = (0i32, 0i32);
    for (idx, ch) in raw.char_indices() {
        match ch {
            '(' => parens += 1,
            '[' => brackets += 1,
            ')' if parens == 0 => return &raw[..idx],
            ')' => parens -= 1,
            ']' if brackets == 0 => return &raw[..idx],
            ']' => brackets -= 1,
            _ => {}
        }
    }
    raw
}

fn trim_url(raw: &str) -> &str {
    trim_unbalanced_closers(raw).trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '"', '>', '}', '|'])
}

fn is_valid_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else {
        return false;
    };
    !rest.is_empty()
        && url.len() <= MAX_URL_LEN
        && !url.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        && rest.bytes().next().is_some_and(|b| b != b'/')
}

fn file_link(raw: &str) -> Option<RecentLink> {
    let trimmed = raw.trim().trim_matches(|c| matches!(c, '<' | '>' | '"' | '\''));
    let decoded = if let Some(rest) = trimmed.strip_prefix("file://") {
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode(strip_line_and_fragment(path_part))
    } else {
        let base = strip_line_and_fragment(trimmed);
        if base.contains('%') {
            percent_decode(base)
        } else {
            base.to_owned()
        }
    };
    if decoded.is_empty() || crate::files::kind(Path::new(&decoded)).is_none() {
        return None;
    }
    Some(RecentLink {
        kind: "file".into(),
        target: decoded,
        current_turn: true,
    })
}

fn url_link(raw: &str) -> Option<RecentLink> {
    let clean = trim_url(raw.trim().trim_matches(|c| matches!(c, '<' | '>')));
    is_valid_url(clean).then(|| RecentLink {
        kind: "url".into(),
        target: clean.to_owned(),
        current_turn: true,
    })
}

/// Without an end, each opening bracket would read on to the end of the text.
const MAX_TARGET_LEN: usize = 4096;

/// Of all that may open a target, few do not close: what is left of these is not looked at.
const MAX_OPEN_TARGETS: usize = 64;

fn markdown_target_end(rest: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (idx, ch) in rest.char_indices().take_while(|(idx, _)| *idx <= MAX_TARGET_LEN) {
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(idx),
            ')' => depth -= 1,
            '\n' | '\r' => return None,
            _ => {}
        }
    }
    None
}

fn extract_markdown_links(text: &str, out: &mut Vec<(usize, RecentLink)>) {
    let (mut i, mut open) = (0, 0);
    while open < MAX_OPEN_TARGETS
        && let Some(rel) = text[i..].find("](")
    {
        let start = i + rel + 2;
        let Some(end) = markdown_target_end(&text[start..]) else {
            i = start;
            open += 1;
            continue;
        };
        let target = text[start..start + end].trim();
        let link = if target.starts_with("http://") || target.starts_with("https://") {
            url_link(target)
        } else {
            file_link(target)
        };
        if let Some(link) = link {
            out.push((start, link));
        }
        i = start + end + 1;
    }
}

fn extract_backticks(text: &str, out: &mut Vec<(usize, RecentLink)>) {
    let mut offset = 0usize;
    while offset < text.len() {
        let Some(rel) = text[offset..].find('`') else {
            break;
        };
        let open = offset + rel + 1;
        if text[open..].starts_with("``") {
            let after_fence = open + 2;
            offset = text[after_fence..]
                .find("```")
                .map_or(text.len(), |end| after_fence + end + 3);
            continue;
        }
        let Some(close_rel) = text[open..].find('`') else {
            break;
        };
        let inside = &text[open..open + close_rel];
        if !inside.contains('\n') && inside.len() <= 512 {
            if let Some(link) = url_link(inside) {
                out.push((open, link));
            } else if let Some(link) = file_link(inside) {
                out.push((open, link));
            }
        }
        offset = open + close_rel + 1;
    }
}

/// Two stars or tildes are Markdown around the address. What stands `before` it, a quote or a
/// single star, ends it as well: 'https://a.example/x','https://a.example/y'
fn bare_url_end(slice: &str, before: Option<char>) -> Option<usize> {
    let scheme_len = if slice.starts_with("https://") { 8 } else { 7 };
    let after_auth = scheme_len + super::url_host::authority_end(&slice[scheme_len..])?;
    if !matches!(slice.as_bytes().get(after_auth), Some(b'/' | b'?' | b'#')) {
        return Some(after_auth);
    }
    let path = &slice[after_auth..];
    let end = path.char_indices().find(|&(at, c)| {
        let closes = matches!(c, '\'' | '*') && before == Some(c);
        closes || !super::url_host::is_path_char(c) || ["**", "~~"].iter().any(|mark| path[at..].starts_with(mark))
    });
    let path = end.map_or(path, |(at, _)| &path[..at]);
    Some(after_auth + without_particle(path).len())
}

const PARTICLES: &str = "을 를 은 는 이 가 의 와 과 도 만 로 으로 에 에는 에도 에서 에서는 에서도 까지 부터 처럼 보다 이고 이며 라는 이라는 입니다";

/// A Korean particle right behind a path ("…/pull/12를") belongs to the sentence. A name in that
/// script ("/wiki/한국어") is more than one, and "?q=가" asks for it.
fn without_particle(path: &str) -> &str {
    let words = path.trim_end_matches(|c| ".,;:!?'*)]".contains(c));
    let before = PARTICLES.split(' ').filter_map(|particle| words.strip_suffix(particle));
    let mut whole = before.filter(|rest| rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '/'));
    whole.next().unwrap_or(path)
}

fn extract_bare_urls(text: &str, out: &mut Vec<(usize, RecentLink)>) {
    let mut i = 0;
    while i < text.len() {
        let Some(pos) = text[i..].find("http") else { break };
        let start = i + pos;
        let slice = &text[start..];
        if !slice.starts_with("https://") && !slice.starts_with("http://") {
            i = start + 4;
            continue;
        }
        let Some(end) = bare_url_end(slice, text[..start].chars().next_back()) else {
            let scheme_len = if slice.starts_with("https://") { 8 } else { 7 };
            i = start + scheme_len + super::url_host::rejected_len(&slice[scheme_len..]);
            continue;
        };
        if let Some(link) = url_link(&slice[..end]) {
            out.push((start, link));
        }
        i = start + end.max(1);
    }
}

fn extract_bare_files(text: &str, out: &mut Vec<(usize, RecentLink)>) {
    let mut offset = 0usize;
    for part in text.split_whitespace() {
        let pos = text[offset..].find(part).map_or(offset, |r| offset + r);
        offset = pos + part.len();
        let trimmed = part.trim_start_matches(['(', '[', '{', '<', '"', '\'', '`']);
        // File extensions are ASCII, so trailing CJK/Hangul particles ("README.md에")
        // terminate the path while ASCII suffixes ("notes.md.bak") do not.
        let trimmed = trimmed.trim_end_matches(|c: char| {
            !c.is_ascii()
                || matches!(
                    c,
                    '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '>' | '"' | '\'' | '`'
                )
        });
        if trimmed.contains("://") || !trimmed.contains('.') {
            continue;
        }
        if let Some(link) = file_link(trimmed) {
            out.push((pos, link));
        }
    }
}

/// Extracts file paths and web URLs from raw agent markdown/text in order of appearance.
pub(crate) fn extract_from_text(text: &str) -> Vec<RecentLink> {
    let mut found = Vec::new();
    extract_markdown_links(text, &mut found);
    extract_backticks(text, &mut found);
    extract_bare_urls(text, &mut found);
    extract_bare_files(text, &mut found);
    found.sort_by_key(|(pos, _)| *pos);
    found.into_iter().map(|(_, link)| link).collect()
}

/// Extracts file paths and URLs from JSON tool-call arguments.
pub(crate) fn extract_from_tool_args(args: &Value) -> Vec<RecentLink> {
    let mut out = Vec::new();
    let Some(obj) = args.as_object() else {
        return out;
    };
    for key in PATH_KEYS {
        if let Some(val) = obj.get(*key).and_then(Value::as_str)
            && let Some(link) = file_link(val)
        {
            out.push(link);
        }
    }
    for key in URL_KEYS {
        if let Some(val) = obj.get(*key).and_then(Value::as_str)
            && let Some(link) = url_link(val)
        {
            out.push(link);
        }
    }
    out
}

fn extract_patch_files(patch: &str, out: &mut Vec<RecentLink>) {
    const PREFIXES: &[&str] = &["*** Update File: ", "*** Add File: ", "*** Move to: "];
    for segment in patch.split('\n').flat_map(|line| line.split("\\n")) {
        for prefix in PREFIXES {
            if let Some((_, rest)) = segment.split_once(prefix) {
                let path = rest.split(['\\', '"', '\'', '`']).next().unwrap_or("").trim();
                if let Some(link) = file_link(path) {
                    out.push(link);
                }
            }
        }
    }
}

fn extract_codex_view_image(raw: &str, out: &mut Vec<RecentLink>) {
    let Some((_, rest)) = raw.split_once("tools.view_image(") else {
        return;
    };
    out.extend(super::activity::extract_quoted_field(rest, "path").and_then(|path| file_link(&path)));
}

fn extract_codex_tool_call(p: &Value, out: &mut Vec<RecentLink>) {
    if !matches!(p["type"].as_str(), Some("function_call" | "custom_tool_call")) {
        return;
    }
    let Some(raw) = p["arguments"].as_str().or_else(|| p["input"].as_str()) else {
        return;
    };
    if let Ok(args) = serde_json::from_str::<Value>(raw) {
        out.extend(extract_from_tool_args(&args));
        return;
    }
    if p["name"] == "apply_patch" || raw.contains("*** Update File: ") || raw.contains("*** Add File: ") {
        extract_patch_files(raw, out);
    }
    if raw.contains("tools.view_image(") {
        extract_codex_view_image(raw, out);
    }
    if raw.contains("tools.web__run(") {
        let mut urls = Vec::new();
        extract_bare_urls(raw, &mut urls);
        out.extend(urls.into_iter().map(|(_, link)| link));
    }
}

/// Extracts file paths and URLs from tool calls and PR links inside a Claude, Codex, or Pi event.
pub(crate) fn extract_from_event_tools(v: &Value) -> Vec<RecentLink> {
    let mut out = Vec::new();
    if v["type"] == "pr-link"
        && let Some(url) = v["prUrl"].as_str()
        && let Some(link) = url_link(url)
    {
        out.push(link);
    }
    let p = &v["payload"];
    if v["type"] == "response_item" {
        extract_codex_tool_call(p, &mut out);
    }
    let blocks = v["message"]["content"].as_array().or_else(|| p["content"].as_array());
    for b in blocks.into_iter().flatten() {
        if matches!(b["type"].as_str(), Some("tool_use" | "toolCall")) {
            let args = if b["input"].is_object() {
                &b["input"]
            } else {
                &b["arguments"]
            };
            out.extend(extract_from_tool_args(args));
        }
    }
    out
}

pub(crate) fn file_link_from_path(path: &str) -> Option<RecentLink> {
    file_link(path)
}

/// Pushes links into a newest-first deduplicated list capped at `limit`.
pub(crate) fn push_recent(list: &mut Vec<RecentLink>, items: impl IntoIterator<Item = RecentLink>, limit: usize) {
    for item in items {
        if let Some(pos) = list
            .iter()
            .position(|existing| existing.kind == item.kind && existing.target == item.target)
        {
            list.remove(pos);
        }
        list.insert(0, item);
        if list.len() > limit {
            list.truncate(limit);
        }
    }
}

fn normalize_link(
    item: &RecentLink,
    cwd: &Path,
    canonical_cwd: Option<&Path>,
    home: Option<&Path>,
) -> Option<RecentLink> {
    match item.kind.as_str() {
        "url" => url_link(&item.target).map(|mut l| {
            l.current_turn = item.current_turn;
            l
        }),
        "file" => {
            let found = crate::files::locate(cwd, home, &item.target)?;
            let target = canonical_cwd
                .and_then(|root| found.path.strip_prefix(root).ok())
                .unwrap_or(&found.path)
                .to_string_lossy()
                .into_owned();
            Some(RecentLink {
                kind: "file".into(),
                target,
                current_turn: item.current_turn,
            })
        }
        _ => None,
    }
}

type SanitizeKey = (String, Vec<RecentLink>);
type SanitizeCache = HashMap<SanitizeKey, (Instant, Vec<RecentLink>)>;

const SANITIZE_TTL: Duration = Duration::from_secs(15);

fn sanitize_cache() -> &'static Mutex<SanitizeCache> {
    static CACHE: OnceLock<Mutex<SanitizeCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sanitize_uncached(cwd: &str, raw: &[RecentLink]) -> Vec<RecentLink> {
    let cwd_path = Path::new(cwd);
    let canonical_cwd = std::fs::canonicalize(cwd_path).ok();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(MAX_RECENT_LINKS);
    for item in raw {
        if out.len() >= MAX_RECENT_LINKS {
            break;
        }
        if let Some(link) = normalize_link(item, cwd_path, canonical_cwd.as_deref(), home.as_deref())
            && seen.insert((link.kind.clone(), link.target.clone()))
        {
            out.push(link);
        }
    }
    out
}

/// Core validation and normalization of adapter-reported links:
/// - `file` links must resolve through `crate::files::locate()` (exists, previewable, guarded).
/// - `url` links must use `http://` or `https://` with no control/whitespace chars.
/// - Deduplicates after normalization and caps at `MAX_RECENT_LINKS`.
pub(crate) fn sanitize_links(cwd: &str, raw: &[RecentLink]) -> Vec<RecentLink> {
    if raw.is_empty() {
        return Vec::new();
    }
    let key = (cwd.to_owned(), raw.to_vec());
    if let Some((at, cached)) = crate::fs_util::lock(sanitize_cache()).get(&key)
        && at.elapsed() < SANITIZE_TTL
    {
        return cached.clone();
    }
    let out = sanitize_uncached(cwd, raw);
    let mut cache = crate::fs_util::lock(sanitize_cache());
    if cache.len() >= 128 {
        cache.retain(|_, (at, _)| at.elapsed() < SANITIZE_TTL);
        if cache.len() >= 128 {
            cache.clear();
        }
    }
    cache.insert(key, (Instant::now(), out.clone()));
    out
}
