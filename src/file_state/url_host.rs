//! Where the host of a URL written out as text ends. web/src/url-host.ts reads the
//! terminal with the same code point lists and rules, and tests/bare-urls.json
//! holds the cases both must agree on.

use std::sync::OnceLock;

/// Characters beyond ASCII that are never part of a host: all but letters, decimal
/// digits and marks, so punctuation ("।", "،"), symbols, spaces, superscripts and
/// circled forms ("example.com¹", "㉠") end it. Hex ranges matching
/// the Unicode property check in web/src/url-host.ts.
const NOT_HOST_TEXT: &str = concat!(
    "80-a9 ab-b4 b6-b9 bb-bf d7 f7 2c2-2c5 2d2-2df 2e5-2eb 2ed 2ef-2ff 375 37e 384-385 387 3f6 482 ",
    "55a-55f 589-58f 5be 5c0 5c3 5c6 5f3-60f 61b-61f 66a-66d 6d4 6dd-6de 6e9 6fd-6fe 700-70f 7f6-7f9 ",
    "7fe-7ff 830-83e 85e 888 890-891 8e2 964-965 970 9f2-9fb 9fd a76 af0-af1 b70 b72-b77 bf0-bfa ",
    "c77-c7f c84 d4f d58-d5e d70-d79 df4 e3f e4f e5a-e5b f01-f17 f1a-f1f f2a-f34 f36 f38 f3a-f3d f85 ",
    "fbe-fc5 fc7-fda 104a-104f 109e-109f 10fb 1360-137c 1390-1399 1400 166d-166e 1680 169b-169c ",
    "16eb-16f0 1735-1736 17d4-17d6 17d8-17db 17f0-180a 180e 1940-1945 19da-19ff 1a1e-1a1f 1aa0-1aa6 ",
    "1aa8-1aad 1b4e-1b4f 1b5a-1b6a 1b74-1b7f 1bfc-1bff 1c3b-1c3f 1c7e-1c7f 1cc0-1cc7 1cd3 1fbd ",
    "1fbf-1fc1 1fcd-1fcf 1fdd-1fdf 1fed-1fef 1ffd-2070 2074-207e 2080-208e 20a0-20c1 2100-2101 ",
    "2103-2106 2108-2109 2114 2116-2118 211e-2123 2125 2127 2129 212e 213a-213b 2140-2144 214a-214d ",
    "214f-2182 2185-2bff 2ce5-2cea 2cf9-2cff 2d70 2e00-2e2e 2e30-3004 3007-3029 3030 3036-303a ",
    "303d-303f 309b-309c 30a0 30fb 3190-319f 31c0-31ef 3200-33ff 4dc0-4dff a490-a4c6 a4fe-a4ff ",
    "a60d-a60f a673 a67e a6e6-a6ef a6f2-a716 a720-a721 a789-a78a a828-a82b a830-a839 a874-a877 ",
    "a8ce-a8cf a8f8-a8fa a8fc a92e-a92f a95f a9c1-a9cd a9de-a9df aa5c-aa5f aa77-aa79 aade-aadf ",
    "aaf0-aaf1 ab5b ab6a-ab6b abeb d800-f8ff fb29 fbb2-fbd2 fd3e-fd4f fd90-fd91 fdc8-fdcf fdfc-fdff ",
    "fe10-fe19 fe30-fe6b feff-ff0f ff1a-ff20 ff3b-ff40 ff5b-ff65 ffe0-fffd 10100-101fc 102e1-102fb ",
    "10320-10323 10341 1034a 1039f 103d0-103d5 1056f 10857-1085f 10877-1087f 108a7-108af 108fb-108ff ",
    "10916-1091f 1093f 109bc-109bd 109c0-109ff 10a40-10a58 10a7d-10a7f 10a9d-10a9f 10ac8 10aeb-10af6 ",
    "10b39-10b3f 10b58-10b5f 10b78-10b7f 10b99-10baf 10cfa-10cff 10d6e 10d8e-10e7e 10ead 10ed0-10ed8 ",
    "10f1d-10f26 10f51-10f59 10f86-10f89 10fc5-10fcb 11047-11065 110bb-110c1 110cd 11140-11143 ",
    "11174-11175 111c5-111c8 111cd 111db 111dd-111f4 11238-1123d 112a9 113d4-113d8 1144b-1144f ",
    "1145a-1145d 114c6 115c1-115d7 11641-11643 11660-1166c 116b9 1173a-1173f 1183b 118ea-118f2 ",
    "11944-11946 119e2 11a3f-11a46 11a9a-11a9c 11a9e-11aa2 11b00-11b09 11be1 11c41-11c45 11c5a-11c71 ",
    "11ef7-11ef8 11f43-11f4f 11fc0-11fff 12400-12474 12ff1-12ff2 13430-1343f 16a6e-16a6f 16af5 ",
    "16b37-16b3f 16b44-16b45 16b5b-16b61 16d6d-16d6f 16e80-16e9a 16fe2 16ff4-16ff6 1bc9c 1bc9f-1ccef ",
    "1ccfa-1cef0 1cf50-1d164 1d16a-1d16c 1d173-1d17a 1d183-1d184 1d18c-1d1a9 1d1ae-1d241 1d245-1d378 ",
    "1d6c1 1d6db 1d6fb 1d715 1d735 1d74f 1d76f 1d789 1d7a9 1d7c3 1d800-1d9ff 1da37-1da3a 1da6d-1da74 ",
    "1da76-1da83 1da85-1da8b 1e14f 1e2ff 1e5ff 1e8c7-1e8cf 1e95e-1ed3d 1eef0-1fbef 1fbfa e0001-e007f ",
    "f0000-10fffd",
);
/// Hangul, Han, kana, Thai, Lao, Myanmar and Khmer, written without spaces: a
/// particle or the next word can follow a host directly ("example.com에서",
/// "example.comで", "example.comครับ").
const UNSPACED: &[(u32, u32)] = &[
    (0x0e00, 0x0eff),
    (0x1000, 0x109f),
    (0x1100, 0x11ff),
    (0x1780, 0x17ff),
    (0x2e80, 0x2fdf),
    (0x3005, 0x3007),
    (0x3021, 0x3029),
    (0x3031, 0x3035),
    (0x3038, 0x303c),
    (0x3041, 0x30ff),
    (0x3131, 0x318e),
    (0x31f0, 0x31ff),
    (0x3400, 0x4dbf),
    (0x4e00, 0x9fff),
    (0xa960, 0xa97f),
    (0xac00, 0xd7ff),
    (0xf900, 0xfaff),
    (0xff66, 0xffdc),
    (0x20000, 0x3ffff),
];
/// What URL parsing reads as a dot, and joiners and invisible characters it keeps
/// inside or drops from a label: a host cut there would be a different host.
fn is_joiner(c: char) -> bool {
    matches!(c as u32, 0xad | 0x180e | 0x200b..=0x200d | 0x2060..=0x2064 | 0x206a..=0x206f |
        0x3002 | 0xfeff | 0xff0e | 0xff61 | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a)
}

fn not_host() -> &'static [(u32, u32)] {
    static TABLE: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        NOT_HOST_TEXT
            .split_whitespace()
            .filter_map(|token| {
                let (from, to) = token.split_once('-').unwrap_or((token, token));
                Some((u32::from_str_radix(from, 16).ok()?, u32::from_str_radix(to, 16).ok()?))
            })
            .collect()
    })
}

/// Whether `c` lies in one of the sorted, disjoint ranges.
fn in_sorted(c: char, ranges: &[(u32, u32)]) -> bool {
    let cp = c as u32;
    let at = ranges.partition_point(|&(_, to)| to < cp);
    ranges.get(at).is_some_and(|&(from, _)| from <= cp)
}

fn in_ranges(c: char, ranges: &[(u32, u32)]) -> bool {
    let cp = c as u32;
    ranges.iter().any(|&(a, b)| a <= cp && cp <= b)
}

fn is_host_char(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')
    } else {
        !in_sorted(c, not_host())
    }
}

/// What a URL goes on with behind its host: what the grammar allows there, and letters of any script.
pub(super) fn is_path_char(c: char) -> bool {
    is_host_char(c) || "~:/?#[]@!$&'()*+,;=%".contains(c)
}

fn is_unspaced(c: char) -> bool {
    in_ranges(c, UNSPACED)
}

fn is_label_char(c: char) -> bool {
    is_host_char(c) && !matches!(c, '.' | '-' | '_')
}

fn port_end(rest: &str, end: usize) -> usize {
    if rest[end..].starts_with(':') {
        let digits = rest[end + 1..].bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            return end + 1 + digits;
        }
    }
    end
}

/// "user@host" and "token:secret@host": the host is not where the text starts.
fn userinfo_end(rest: &str) -> Option<usize> {
    for (at, c) in rest.char_indices() {
        if c == '@' {
            return Some(at + 1);
        }
        if c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '<' | '>') {
            return None;
        }
    }
    None
}

fn stops_inside_host(rest: &str, end: usize) -> bool {
    let mut after = rest[end..].chars();
    rest[end..].starts_with('%')
        || (after.next().is_some_and(is_joiner)
            && after
                .next()
                .is_some_and(|c| c == '%' || is_host_char(c) || is_joiner(c)))
}

fn has_later_label(s: &str) -> bool {
    s.match_indices('.')
        .any(|(i, _)| s[i + 1..].chars().next().is_some_and(|c| c != '.'))
}

/// Where a host ends in its run of host characters. `cut`: an unspaced script
/// straight after another script's letter or digit, in the last label, is the
/// sentence going on, so the host ends there. `mixed`: in an earlier label
/// ("abc한국.kr") it may be part of the host when that script runs to the dot.
struct HostEnd {
    end: usize,
    cut: bool,
    mixed: bool,
}

/// `None` when other letters follow such a script in an earlier label
/// ("example.com에서v2.json"): the end is unknown.
fn particle_start(run: &str) -> Option<HostEnd> {
    let mut prev: Option<char> = None;
    let mut mixed = false;
    for (at, c) in run.char_indices() {
        let after_other = prev.is_some_and(|p| !is_unspaced(p) && is_label_char(p));
        prev = Some(c);
        if !is_unspaced(c) || !after_other {
            continue;
        }
        let tail = &run[at..];
        if !has_later_label(tail) {
            return Some(HostEnd {
                end: at,
                cut: true,
                mixed,
            });
        }
        if !tail[..tail.find('.').unwrap_or(tail.len())].chars().all(is_unspaced) {
            return None;
        }
        mixed = true;
    }
    Some(HostEnd {
        end: run.len(),
        cut: false,
        mixed,
    })
}

/// A path or port after the host: "?", "#" or a bare ":" may close the sentence.
fn path_or_port_at(rest: &str, end: usize) -> bool {
    let after = &rest.as_bytes()[end..];
    after.first() == Some(&b'/') || (after.first() == Some(&b':') && after.get(1).is_some_and(u8::is_ascii_digit))
}

fn ipv6_end(rest: &str) -> Option<usize> {
    let close = rest.find(']')?;
    let inside = &rest[1..close];
    (!inside.is_empty() && inside.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')).then_some(close + 1)
}

/// The length of the host and port at the start of `rest`, or `None` when no
/// host can be told apart from the text around it: a link to a different host is
/// worse than none.
pub(super) fn authority_end(rest: &str) -> Option<usize> {
    if rest.starts_with('[') {
        return Some(port_end(rest, ipv6_end(rest)?));
    }
    if userinfo_end(rest).is_some() {
        return None;
    }
    let run_end = rest.find(|c: char| !is_host_char(c)).unwrap_or(rest.len());
    let host = particle_start(&rest[..run_end]).filter(|host| host.end > 0)?;
    if !host.cut && stops_inside_host(rest, run_end) {
        return None;
    }
    // A last label in an unspaced script ("도메인.한국에서") or such a script inside
    // an earlier label gives no sign of where the sentence starts, unless a path or
    // port follows the host.
    let name = rest[..host.end].trim_end_matches('.');
    let label = name.rsplit('.').next().unwrap_or(name);
    if (host.mixed || label.chars().any(is_unspaced)) && !path_or_port_at(rest, host.end) {
        return None;
    }
    Some(port_end(rest, host.end))
}

/// How far text that starts like an address but names no host reaches: to a
/// space, a quote, bracket or comma, or punctuation beyond ASCII ("，", "。"), so
/// that no address inside it is offered and a later one still is.
pub(super) fn rejected_len(rest: &str) -> usize {
    // Do not restart inside userinfo or an encoded host and expose a nested URL.
    let start = userinfo_end(rest).unwrap_or(0);
    for (offset, c) in rest[start..].char_indices() {
        let at = start + offset;
        if is_joiner(c) && rest[at + c.len_utf8()..].starts_with('%') {
            continue;
        }
        if c.is_whitespace()
            || matches!(c, '"' | '\'' | '`' | '<' | '>' | '(' | ')' | ',')
            || (!c.is_ascii() && in_sorted(c, not_host()))
        {
            return at;
        }
    }
    rest.len()
}
