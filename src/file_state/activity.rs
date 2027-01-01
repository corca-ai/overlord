use serde_json::Value;
use std::path::Path;

pub(super) enum ActivityUpdate {
    /// Meaningful action or progress update — always replaces previous activity.
    Strong(String),
    /// Low-signal waiting/thinking — only shown if we have no meaningful activity yet.
    Fallback(String),
}

pub(crate) fn clip_activity(text: &str, max: usize) -> Option<String> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return None;
    }
    let mut chars = normalized.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    Some(out)
}

pub(crate) fn format_activity(name: &str, detail: Option<&str>) -> String {
    match detail.and_then(|d| clip_activity(d, 90)) {
        Some(d) => format!("{name}: {d}"),
        None => name.to_string(),
    }
}

fn clean_command(raw: &str) -> Option<String> {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))?;
    // Strip leading `cd <dir> && ` boilerplate so the actual command is visible.
    let cmd = if let Some(rest) = line.strip_prefix("cd ") {
        rest.split_once("&&").map(|(_, tail)| tail.trim()).unwrap_or(line)
    } else {
        line
    };
    clip_activity(cmd, 80)
}

fn path_basename(s: &str) -> Option<String> {
    let trimmed = s.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let short = Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(trimmed);
    clip_activity(short, 60)
}

/// What follows the opening quote of a field's string, and that quote, in JavaScript or JSON.
fn quoted_field<'a>(src: &'a str, key: &str) -> Option<(&'a str, char)> {
    src.match_indices(key).find_map(|(at, _)| {
        if src[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let rest = &src[at + key.len()..];
        let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest).trim_start();
        let value = rest.strip_prefix(':')?.trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
        Some((&value[1..], quote))
    })
}

pub(super) fn extract_quoted_field(src: &str, key: &str) -> Option<String> {
    let (rest, quote) = quoted_field(src, key)?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | None => break,
                Some(esc) => out.push(esc),
            }
        } else if c == quote {
            break;
        } else {
            out.push(c);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn extract_eval_load_cmd(rest: &str) -> Option<String> {
    let after_call = rest.split_once(")(")?.1.trim_start();
    let quote = after_call.chars().next().filter(|&c| matches!(c, '`' | '"' | '\''))?;
    let body = &after_call[quote.len_utf8()..];
    let cmd = body.split(quote).next()?;
    clean_command(cmd)
}

fn parse_apply_patch(rest: &str) -> ActivityUpdate {
    const MARKERS: [(&str, &str); 3] = [
        ("*** Update File: ", "Edit"),
        ("*** Add File: ", "Create"),
        ("*** Delete File: ", "Delete"),
    ];
    for (marker, verb) in MARKERS {
        if let Some((_, tail)) = rest.split_once(marker) {
            let path = tail.split(['\n', '\\', '"']).next().unwrap_or("").trim();
            if let Some(name) = path_basename(path) {
                return ActivityUpdate::Strong(format!("{verb} {name}"));
            }
        }
    }
    ActivityUpdate::Strong("Patching files".into())
}

fn parse_codex_web(rest: &str) -> ActivityUpdate {
    if let Some(q) = extract_quoted_field(rest, "q").and_then(|s| clip_activity(&s, 80)) {
        return ActivityUpdate::Strong(format!("WebSearch: {q}"));
    }
    if let Some(url) = extract_quoted_field(rest, "ref_id").and_then(|s| clip_activity(&s, 80)) {
        return ActivityUpdate::Strong(format!("WebFetch: {url}"));
    }
    ActivityUpdate::Strong("WebSearch".into())
}

/// Parse Codex's `exec` JS wrapper (`tools.apply_patch(...)`, `tools.exec_command({cmd:...})`,
/// `eval(load(...))(...)`, `tools.web__run(...)`, `tools.view_image(...)`) into clean activity.
fn parse_codex_exec(input: &str) -> Option<ActivityUpdate> {
    if let Some((_, rest)) = input.split_once("apply_patch(") {
        return Some(parse_apply_patch(rest));
    }
    if let Some((_, rest)) = input.split_once("exec_command(") {
        let label = extract_quoted_field(rest, "cmd")
            .and_then(|c| clean_command(&c))
            .map_or_else(|| "Running command".into(), |cmd| format!("Run: {cmd}"));
        return Some(ActivityUpdate::Strong(label));
    }
    if let Some((_, rest)) = input.split_once("tools.web__run(") {
        return Some(parse_codex_web(rest));
    }
    if let Some((_, rest)) = input.split_once("tools.view_image(") {
        let file = extract_quoted_field(rest, "path").and_then(|p| path_basename(&p));
        return Some(ActivityUpdate::Strong(
            file.map_or_else(|| "View image".into(), |f| format!("View {f}")),
        ));
    }
    if let Some((_, rest)) = input.split_once("eval(load(") {
        return extract_eval_load_cmd(rest).map(|cmd| ActivityUpdate::Strong(format!("Run: {cmd}")));
    }
    if input.contains("write_stdin(")
        || input.contains("ALL_TOOLS")
        || input.trim_start().starts_with("store(")
        || input.contains("tools.")
    {
        return None;
    }
    clean_command(input).map(|cmd| ActivityUpdate::Strong(format!("Run: {cmd}")))
}

fn parse_json_arg(raw: &Value) -> Option<Value> {
    if raw.is_object() {
        return Some(raw.clone());
    }
    raw.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok())
}

fn get_arg_str(obj: Option<&Value>, keys: &[&str]) -> Option<String> {
    let map = obj?.as_object()?;
    keys.iter().find_map(|k| map.get(*k)?.as_str().map(String::from))
}

pub(crate) fn short_tool_name(name: &str) -> &str {
    name.rsplit(['.', ':'])
        .next()
        .unwrap_or(name)
        .rsplit("__")
        .next()
        .unwrap_or(name)
}

fn parse_message_tool(short: &str, obj: Option<&Value>) -> ActivityUpdate {
    let target = get_arg_str(obj, &["target", "recipient"]).and_then(|t| path_basename(&t));
    let label = match short {
        "followup_task" => "Task",
        "interrupt_agent" => "Interrupt",
        _ => "Message",
    };
    ActivityUpdate::Strong(match target {
        Some(t) => format!("{label} → {t}"),
        None => label.into(),
    })
}

fn parse_file_tool(short: &str, obj: Option<&Value>) -> ActivityUpdate {
    let verb = match short.to_ascii_lowercase().as_str() {
        "edit" => "Edit",
        "write" => "Write",
        _ => "Read",
    };
    let file = get_arg_str(obj, &["file_path", "path"]).and_then(|p| path_basename(&p));
    ActivityUpdate::Strong(match file {
        Some(f) => format!("{verb} {f}"),
        None => verb.into(),
    })
}

fn parse_question_tool(obj: Option<&Value>) -> ActivityUpdate {
    let q = obj
        .and_then(|v| {
            v["questions"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|q| q["question"].as_str().or_else(|| q["title"].as_str()))
                .or_else(|| v["message"].as_str())
        })
        .and_then(|s| clip_activity(s, 100));
    ActivityUpdate::Strong(q.unwrap_or_else(|| "Question".into()))
}

fn parse_shell_tool(obj: Option<&Value>) -> ActivityUpdate {
    let cmd = get_arg_str(obj, &["description"])
        .and_then(|d| clip_activity(&d, 80))
        .or_else(|| get_arg_str(obj, &["command", "cmd"]).and_then(|c| clean_command(&c)));
    ActivityUpdate::Strong(format_activity("Run", cmd.as_deref()))
}

fn parse_misc_tool(short: &str, obj: Option<&Value>) -> ActivityUpdate {
    let (label, keys, max) = match short {
        "Grep" | "Glob" => ("Search", &["pattern"][..], 60),
        "Agent" | "spawn_agent" => ("Agent", &["task_name", "description", "message"][..], 80),
        "WebSearch" | "WebFetch" => (short, &["query", "url"][..], 80),
        _ => (
            short,
            &[
                "description",
                "action_summary",
                "action",
                "reason",
                "query",
                "pattern",
                "url",
                "path",
                "file_path",
                "command",
                "cmd",
            ][..],
            80,
        ),
    };
    let detail = get_arg_str(obj, keys).and_then(|s| clip_activity(&s, max));
    ActivityUpdate::Strong(format_activity(label, detail.as_deref()))
}

fn parse_named_tool(name: &str, args: &Value) -> Option<ActivityUpdate> {
    let obj = parse_json_arg(args);
    let obj_ref = obj.as_ref();
    let short = short_tool_name(name);
    match short {
        "wait_agent" => Some(ActivityUpdate::Fallback("Waiting for subagent…".into())),
        "sleep" | "wait" | "Yield" | "ScheduleWakeup" => Some(ActivityUpdate::Fallback("Waiting…".into())),
        "list_agents" | "ToolSearch" | "TaskStop" => None,
        "send_message" | "SendMessage" | "followup_task" | "interrupt_agent" => {
            Some(parse_message_tool(short, obj_ref))
        }
        "Bash" | "bash" | "shell" | "shell_command" => Some(parse_shell_tool(obj_ref)),
        "Edit" | "edit" | "Write" | "write" | "Read" | "read" => Some(parse_file_tool(short, obj_ref)),
        "AskUserQuestion"
        | "request_user_input"
        | "request_user_input_async"
        | "send_user_message"
        | "send_message_to_user_async" => Some(parse_question_tool(obj_ref)),
        _ => Some(parse_misc_tool(short, obj_ref)),
    }
}

fn extract_reasoning_activity(p: &Value) -> ActivityUpdate {
    let summary = p["summary"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find_map(|item| item["text"].as_str().or_else(|| item.as_str()))
        })
        .and_then(|s| clip_activity(s, 90));
    match summary {
        Some(s) => ActivityUpdate::Strong(format!("Thinking: {s}")),
        None => ActivityUpdate::Fallback("Thinking…".into()),
    }
}

fn extract_commentary_activity(p: &Value) -> Option<ActivityUpdate> {
    let text = p["content"]
        .as_array()?
        .iter()
        .filter(|b| matches!(b["type"].as_str(), Some("text" | "output_text")))
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    clip_activity(&text, 100).map(ActivityUpdate::Strong)
}

fn extract_response_item_activity(p: &Value) -> Option<ActivityUpdate> {
    match p["type"].as_str()? {
        "custom_tool_call" => {
            let name = p["name"].as_str()?;
            if name == "exec" {
                p["input"].as_str().and_then(parse_codex_exec)
            } else {
                parse_named_tool(name, &p["input"])
            }
        }
        "function_call" => parse_named_tool(p["name"].as_str()?, &p["arguments"]),
        "reasoning" => Some(extract_reasoning_activity(p)),
        "message" if p["role"] == "assistant" && p["phase"] == "commentary" => extract_commentary_activity(p),
        _ => None,
    }
}

fn extract_assistant_block_activity(b: &Value) -> Option<ActivityUpdate> {
    match b["type"].as_str() {
        Some("tool_use") => parse_named_tool(b["name"].as_str()?, &b["input"]),
        Some("toolCall") => parse_named_tool(b["name"].as_str()?, &b["arguments"]),
        Some("thinking") => {
            let thought = b["thinking"]
                .as_str()
                .or_else(|| b["text"].as_str())
                .and_then(|s| clip_activity(s, 90));
            Some(match thought {
                Some(s) => ActivityUpdate::Strong(format!("Thinking: {s}")),
                None => ActivityUpdate::Fallback("Thinking…".into()),
            })
        }
        _ => None,
    }
}

fn extract_assistant_activity(v: &Value) -> Option<ActivityUpdate> {
    let blocks = v["message"]["content"].as_array()?;
    // Prefer mid-turn visible text (human-readable progress explanation) or concrete tool calls.
    let stop_reason = v["message"]["stop_reason"]
        .as_str()
        .or_else(|| v["message"]["stopReason"].as_str());
    if matches!(stop_reason, Some("tool_use" | "toolUse")) {
        let mid_text = blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(t) = clip_activity(&mid_text, 100) {
            return Some(ActivityUpdate::Strong(t));
        }
    }
    blocks.iter().rev().find_map(extract_assistant_block_activity)
}

pub(super) fn extract_activity(v: &Value) -> Option<ActivityUpdate> {
    if v["isSidechain"] == true || v["isMeta"] == true {
        return None;
    }
    match v["type"].as_str()? {
        "response_item" => extract_response_item_activity(&v["payload"]),
        "assistant" | "message" if v["message"]["role"] == "assistant" => extract_assistant_activity(v),
        _ => None,
    }
}

/// The tools that a record calls, each with its ID. Waiting is not worth a word.
pub(super) fn tool_labels(v: &Value) -> Vec<(Option<String>, String)> {
    let label = |id: &Value, update| match update {
        Some(ActivityUpdate::Strong(text)) => Some((id.as_str().map(String::from), text)),
        _ => None,
    };
    let p = &v["payload"];
    if matches!(p["type"].as_str(), Some("custom_tool_call" | "function_call")) {
        return label(&p["call_id"], extract_response_item_activity(p))
            .into_iter()
            .collect();
    }
    let blocks = v["message"]["content"].as_array().map_or(&[][..], Vec::as_slice);
    let calls = blocks
        .iter()
        .filter(|b| matches!(b["type"].as_str(), Some("tool_use" | "toolCall")));
    calls
        .filter_map(|b| label(&b["id"], extract_assistant_block_activity(b)))
        .collect()
}

pub(super) fn is_generic_activity(s: &str) -> bool {
    matches!(s, "Thinking…" | "Waiting…" | "Waiting for subagent…")
}
