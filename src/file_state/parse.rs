use serde_json::Value;

fn tagged<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    Some(
        text.split_once(&format!("<{tag}>"))?
            .1
            .split_once(&format!("</{tag}>"))?
            .0
            .trim(),
    )
}

/// Claude records slash commands, shell escapes, their output and the interrupt
/// marker as ordinary user text. `Some(None)`: not a request at all.
/// `Some(Some(_))`: a command, shown as the user typed it instead of its markup.
fn local_input(text: &str) -> Option<Option<String>> {
    let text = text.trim_start();
    const IGNORED: [&str; 4] = [
        "<local-command-",
        "<bash-stdout>",
        "<bash-stderr>",
        "[Request interrupted by user",
    ];
    if IGNORED.iter().any(|p| text.starts_with(p)) {
        return Some(None);
    }
    if text.starts_with("<bash-input>") {
        return Some(tagged(text, "bash-input").map(|c| format!("!{c}")));
    }
    // Codex's form of the same shell escape carries the command and its result.
    if text.starts_with("<user_shell_command>") {
        return Some(tagged(text, "command").map(|c| format!("!{c}")));
    }
    if text.starts_with("<command-name>") || text.starts_with("<command-message>") {
        return Some(
            tagged(text, "command-name")
                .filter(|name| !name.is_empty())
                .map(|name| format!("{name} {}", tagged(text, "command-args").unwrap_or(""))),
        );
    }
    None
}

/// Whether a Claude user record is such local input. It starts no task: most
/// commands never reach the model, and a prompt command's turn is timed by the
/// session status instead.
pub(super) fn is_local_input(v: &Value) -> bool {
    user_text(v).is_some_and(|text| local_input(text).is_some())
}

/// The text of a Claude user record: a plain string, or its first text block.
fn user_text(v: &Value) -> Option<&str> {
    let content = &v["message"]["content"];
    content.as_str().or_else(|| {
        content
            .as_array()
            .and_then(|blocks| blocks.iter().find_map(|b| b["text"].as_str()))
    })
}

/// Esc ends a Claude turn without an `end_turn` or `turn_duration` record; the
/// marker is the only trace of when. Left open, that task's start would be taken
/// for the start of whatever turn the session status reports next.
pub(super) fn is_interrupt(v: &Value) -> bool {
    v["type"] == "user"
        && user_text(v).is_some_and(|text| text.trim_start().starts_with("[Request interrupted by user"))
}

fn is_injected_message(text: &str) -> bool {
    const PREFIXES: [&str; 4] = [
        "<task-notification>",
        "<teammate-message",
        "<cross-session-message",
        "Another Claude session sent a message",
    ];
    PREFIXES.iter().any(|p| text.starts_with(p))
}

fn strip_one_injected_tag(text: &str) -> Option<Option<&str>> {
    const TAGS: [&str; 6] = [
        "environment_context",
        "turn_aborted",
        "INSTRUCTIONS",
        "skill",
        "subagent_notification",
        "codex_internal_context",
    ];
    for tag in TAGS {
        let matches = text.starts_with(&format!("<{tag}>"))
            || text.starts_with(&format!("<{tag} "))
            || (tag == "INSTRUCTIONS" && text.starts_with("# AGENTS.md instructions"));
        if matches {
            return Some(text.split_once(&format!("</{tag}>")).map(|(_, r)| r.trim()));
        }
    }
    None
}

fn strip_pasted_content(text: &str) -> Option<&str> {
    if !text.starts_with("<pasted_content") {
        return None;
    }
    let open_end = text.find('>')?;
    let body_and_rest = &text[open_end + 1..];
    let close_start = body_and_rest.find("</pasted_content")?;
    let close_tail = &body_and_rest[close_start..];
    let close_end = close_tail.find('>')?;
    let after = close_tail[close_end + 1..].trim();
    if !after.is_empty() {
        return Some(after);
    }
    Some(body_and_rest[..close_start].trim())
}

fn strip_injected_tags(mut text: &str) -> Option<&str> {
    loop {
        if let Some(rest) = strip_one_injected_tag(text) {
            text = rest?;
        } else if let Some(rest) = strip_pasted_content(text) {
            text = rest;
        } else {
            return Some(text);
        }
    }
}

fn truncate_normalized(text: &str) -> Option<String> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return None;
    }
    let mut chars = normalized.chars();
    let mut prefix: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        prefix.push('…');
    }
    Some(prefix)
}

/// Only retain a bounded, one-line prefix, never tool results or injected context.
pub(crate) fn request_prefix(text: &str) -> Option<String> {
    let mut text = text.trim();
    if is_injected_message(text) {
        return None;
    }
    let command = local_input(text);
    if let Some(command) = &command {
        text = command.as_deref()?.trim();
    }
    let text = strip_injected_tags(text)?;
    if let Some(reply) = crate::questions::reply_text(text) {
        return reply.and_then(|s| request_prefix(&s));
    }
    truncate_normalized(text)
}

fn user_content(content: &Value) -> Option<String> {
    if let Some(s) = content.as_str() {
        return request_prefix(s);
    }
    let blocks = content.as_array()?;
    if blocks.iter().any(|b| b["type"] == "tool_result") {
        return None;
    }
    let text = blocks
        .iter()
        .filter(|b| matches!(b["type"].as_str(), Some("text" | "input_text")))
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    request_prefix(&text).or_else(|| {
        blocks
            .iter()
            .any(|b| matches!(b["type"].as_str(), Some("image" | "input_image" | "image_url")))
            .then(|| "[image]".into())
    })
}

fn is_ignored_user_record(v: &Value) -> bool {
    const FLAGS: [&str; 5] = [
        "isMeta",
        "isSidechain",
        "isCompactSummary",
        "isVisibleInTranscriptOnly",
        "queueTranscriptOnly",
    ];
    FLAGS.iter().any(|key| v[*key] == true)
        || v["promptSource"] == "system"
        || v["origin"]["kind"] == "task-notification"
        || v.get("sourceToolAssistantUUID").is_some_and(|v| !v.is_null())
        || v.get("toolUseResult").is_some_and(|v| !v.is_null())
}

pub(super) fn user_request(v: &Value) -> Option<String> {
    if is_ignored_user_record(v) {
        return None;
    }
    let p = &v["payload"];
    match v["type"].as_str()? {
        "event_msg" if p["type"] == "user_message" => user_content(&p["message"]).or_else(|| {
            p["images"]
                .as_array()
                .filter(|a| !a.is_empty())
                .map(|_| "[image]".into())
        }),
        "response_item" if p["type"] == "message" && p["role"] == "user" => user_content(&p["content"]),
        "user" | "message" if v["message"]["role"] == "user" && v["isMeta"] != true && v["isSidechain"] != true => {
            user_content(&v["message"]["content"])
        }
        _ => None,
    }
}

fn assistant_content_value(v: &Value, include_commentary: bool) -> Option<&Value> {
    let p = &v["payload"];
    match v["type"].as_str()? {
        "event_msg" if p["type"] == "agent_message" => Some(&p["message"]),
        "event_msg" if p["type"] == "task_complete" => p.get("last_agent_message"),
        "response_item"
            if p["type"] == "message"
                && p["role"] == "assistant"
                && p["channel"] != "analysis"
                && (include_commentary || p["phase"] != "commentary") =>
        {
            Some(&p["content"])
        }
        "assistant" | "message" if v["message"]["role"] == "assistant" => Some(&v["message"]["content"]),
        _ => None,
    }
}

fn codex_user_briefing(v: &Value) -> Option<String> {
    if v["type"] != "response_item" {
        return None;
    }
    let p = &v["payload"];
    if p["type"] != "function_call"
        || p["name"]
            .as_str()
            .is_none_or(|n| super::activity::short_tool_name(n) != "send_message_to_user_async")
    {
        return None;
    }
    let args = serde_json::from_str::<Value>(p["arguments"].as_str()?).ok()?;
    args["message"].as_str().map(str::to_owned)
}

pub(super) fn assistant_raw_text(v: &Value, include_commentary: bool) -> Option<String> {
    if v["isSidechain"] == true || v["isMeta"] == true {
        return None;
    }
    if let Some(briefing) = codex_user_briefing(v) {
        return Some(briefing);
    }
    let content = assistant_content_value(v, include_commentary)?;
    if let Some(s) = content.as_str() {
        return Some(s.to_owned());
    }
    let text = content
        .as_array()?
        .iter()
        .filter(|b| matches!(b["type"].as_str(), Some("text" | "output_text")))
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if text.trim().is_empty()
        && v["type"] == "message"
        && v["message"]["role"] == "assistant"
        && v["message"]["stopReason"] == "error"
        && let Some(err) = v["message"]["errorMessage"].as_str().filter(|s| !s.trim().is_empty())
    {
        return Some(err.to_owned());
    }
    Some(text)
}

pub(super) fn assistant_response(v: &Value) -> Option<String> {
    let text = assistant_raw_text(v, false)?;
    request_prefix(&text)
}

pub(super) fn is_assistant_turn_stop(v: &Value) -> bool {
    (v["type"] == "assistant"
        && matches!(
            v["message"]["stop_reason"].as_str(),
            Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal")
        ))
        || (v["type"] == "message"
            && v["message"]["role"] == "assistant"
            && matches!(
                v["message"]["stopReason"].as_str(),
                Some("stop" | "length" | "error" | "aborted")
            ))
}

fn parse_fraction_ms(fraction: &str) -> Option<u64> {
    if fraction.is_empty() {
        return Some(0);
    }
    let digits = fraction.strip_prefix('.')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(
        digits
            .bytes()
            .take(3)
            .enumerate()
            .map(|(i, b)| (b - b'0') as u64 * [100, 10, 1][i])
            .sum(),
    )
}

/// Rollouts use UTC RFC3339; reject unsupported offsets rather than invent a time.
pub(super) fn timestamp(s: &str) -> Option<u64> {
    if s.len() < 20 || !s.ends_with('Z') {
        return None;
    }
    let secs = crate::fs_util::parse_utc_iso_secs(s.get(..19)?)?;
    if secs < 0 {
        return None;
    }
    let ms = parse_fraction_ms(s.get(19..s.len() - 1)?)?;
    Some(secs as u64 * 1000 + ms)
}
