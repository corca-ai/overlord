use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

fn unquote_arg(v: &serde_json::Value) -> Option<String> {
    let s = v.as_str()?;
    serde_json::from_str::<String>(s)
        .ok()
        .or_else(|| Some(s.trim_matches('"').to_string()))
}

fn format_ask_question(args: &serde_json::Value) -> Option<String> {
    let parsed = args["questions"]
        .as_str()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .or_else(|| args.get("questions").cloned());
    let q = parsed
        .as_ref()
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|q| q["question"].as_str())
        .and_then(|s| crate::file_state::clip_activity(s, 100));
    Some(q.unwrap_or_else(|| "Question".into()))
}

fn format_update_steps(args: &serde_json::Value) -> Option<String> {
    let raw = args["steps"].as_str()?;
    let steps: serde_json::Value = serde_json::from_str(raw).ok()?;
    let active = steps.as_array()?.iter().find(|s| s["status"] == "in_progress")?;
    active["title"].as_str().map(String::from)
}

fn format_run_command(args: &serde_json::Value) -> Option<String> {
    if let Some(summary) = unquote_arg(&args["toolSummary"]).filter(|s| !s.trim().is_empty()) {
        return Some(summary);
    }
    let cmd = unquote_arg(&args["CommandLine"])
        .and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from));
    Some(crate::file_state::format_activity("Run", cmd.as_deref()))
}

fn format_file_tool(name: &str, args: &serde_json::Value) -> Option<String> {
    let verb = match name {
        "edit_file" => "Edit",
        "write_file" => "Write",
        _ => "Read",
    };
    let file = unquote_arg(&args["Path"]).map(|p| {
        Path::new(&p)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&p)
            .to_string()
    });
    Some(match file {
        Some(f) => format!("{verb} {f}"),
        None => verb.into(),
    })
}

fn labeled_arg(label: &str, args: &serde_json::Value, key: &str) -> Option<String> {
    let val = unquote_arg(&args[key]).filter(|s| !s.trim().is_empty());
    Some(crate::file_state::format_activity(label, val.as_deref()))
}

pub(super) fn format_agy_tool(name: &str, args: &serde_json::Value) -> Option<String> {
    match name {
        "ask_question" => format_ask_question(args),
        "update_steps" => format_update_steps(args),
        "run_command" => format_run_command(args),
        "edit_file" | "write_file" | "read_file" => format_file_tool(name, args),
        "invoke_subagent" => labeled_arg("Subagent", args, "Role"),
        "search_web" => labeled_arg("Search", args, "query"),
        "send_message" => Some("Messaging subagent".into()),
        "exit_plan_mode" => Some("Plan ready".into()),
        "enter_plan_mode" => labeled_arg("Planning", args, "reason"),
        "schedule" => labeled_arg("Schedule", args, "Prompt"),
        "run_workflow" => labeled_arg("Workflow", args, "Description"),
        "finish" => labeled_arg("Finish", args, "result"),
        "manage_task" | "manage_subagents" => None,
        _ => {
            let detail = ["toolSummary", "Description", "query"]
                .iter()
                .find_map(|k| unquote_arg(&args[*k]).filter(|s| !s.trim().is_empty()));
            Some(crate::file_state::format_activity(name, detail.as_deref()))
        }
    }
}

fn planner_tool_activity(v: &serde_json::Value) -> Option<String> {
    for call in v["tool_calls"].as_array()?.iter().rev() {
        if let Some(name) = call["name"].as_str()
            && let Some(formatted) = format_agy_tool(name, &call["args"])
        {
            return Some(formatted);
        }
    }
    None
}

type ActivityCache = HashMap<PathBuf, (SystemTime, u64, Option<String>)>;
type ToolLinksCache = HashMap<PathBuf, (SystemTime, u64, Vec<crate::file_state::RecentLink>)>;

fn activity_cache() -> &'static Mutex<ActivityCache> {
    static CACHE: OnceLock<Mutex<ActivityCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_latest_activity(path: &Path, len: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::Start(len.saturating_sub(32 * 1024))).ok()?;
    let mut bytes = Vec::new();
    file.take(32 * 1024).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut fallback: Option<String> = None;
    for line in text.lines().rev() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v["type"] != "PLANNER_RESPONSE" {
            continue;
        }
        if let Some(activity) = planner_tool_activity(&v) {
            return Some(activity);
        }
        if fallback.is_none()
            && let Some(thinking) = v["thinking"].as_str().filter(|s| !s.trim().is_empty())
        {
            fallback = Some(crate::file_state::format_activity("Thinking", Some(thinking)));
        }
    }
    fallback
}

pub(super) fn latest_activity(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?;
    let len = meta.len();
    {
        let cache = activity_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((m, l, val)) = cache.get(path)
            && *m == mtime
            && *l == len
        {
            return val.clone();
        }
    }
    let val = read_latest_activity(path, len);
    let mut cache = activity_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(path.to_path_buf(), (mtime, len, val.clone()));
    val
}

fn tool_links_cache() -> &'static Mutex<ToolLinksCache> {
    static CACHE: OnceLock<Mutex<ToolLinksCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn collect_planner_links(v: &serde_json::Value, out: &mut Vec<crate::file_state::RecentLink>) {
    if v["type"] == "USER_INPUT" {
        for link in out.iter_mut() {
            link.current_turn = false;
        }
        return;
    }
    if v["type"] != "PLANNER_RESPONSE" {
        return;
    }
    let Some(calls) = v["tool_calls"].as_array() else {
        return;
    };
    for call in calls {
        let path = match call["name"].as_str() {
            Some("read_file" | "edit_file" | "write_file") => unquote_arg(&call["args"]["Path"]),
            Some("run_workflow") => unquote_arg(&call["args"]["ScriptPath"]),
            _ => None,
        };
        if let Some(p) = path
            && let Some(link) = crate::file_state::links::file_link_from_path(&p)
        {
            crate::file_state::links::push_recent(
                out,
                std::iter::once(link),
                crate::file_state::links::MAX_TRACKED_LINKS,
            );
        }
    }
}

fn read_recent_tool_links(path: &Path, len: u64) -> Vec<crate::file_state::RecentLink> {
    let Ok(mut file) = File::open(path) else {
        return Vec::new();
    };
    let tail = 512 * 1024;
    if file.seek(SeekFrom::Start(len.saturating_sub(tail))).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.take(tail).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in String::from_utf8_lossy(&bytes).lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            collect_planner_links(&v, &mut out);
        }
    }
    out
}

pub(super) fn recent_tool_links(path: &Path) -> Vec<crate::file_state::RecentLink> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Vec::new();
    };
    let Ok(mtime) = meta.modified() else {
        return Vec::new();
    };
    let len = meta.len();
    {
        let cache = tool_links_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((m, l, val)) = cache.get(path)
            && *m == mtime
            && *l == len
        {
            return val.clone();
        }
    }
    let val = read_recent_tool_links(path, len);
    let mut cache = tool_links_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.insert(path.to_path_buf(), (mtime, len, val.clone()));
    val
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Antigravity writes each argument as JSON within a string.
    fn quoted(text: &str) -> serde_json::Value {
        json!(json!(text).to_string())
    }

    fn told(name: &str, args: &serde_json::Value) -> Option<String> {
        format_agy_tool(name, args)
    }

    #[test]
    fn a_tool_is_told_in_a_few_words() {
        for (name, key, value, words) in [
            ("run_command", "CommandLine", "\n cargo test\nrm x", "Run: cargo test"),
            ("run_command", "toolSummary", "Run the tests", "Run the tests"),
            ("edit_file", "Path", "/repo/src/main.rs", "Edit main.rs"),
            ("read_file", "", "", "Read"),
            ("search_web", "query", "tmux hooks", "Search: tmux hooks"),
            ("exit_plan_mode", "", "", "Plan ready"),
            ("new_tool", "Description", "plain words", "new_tool: plain words"),
        ] {
            let args = json!({ key: quoted(value) });
            assert_eq!(told(name, &args).as_deref(), Some(words), "{name} {args}");
        }
        assert_eq!(told("manage_task", &json!({})), None);
    }

    #[test]
    fn a_question_and_a_step_are_told_by_their_own_words() {
        let asked = json!([{ "question": "Which one?" }]);
        for questions in [json!(asked.to_string()), asked] {
            let args = json!({ "questions": questions });
            assert_eq!(told("ask_question", &args).as_deref(), Some("Which one?"));
        }
        assert_eq!(told("ask_question", &json!({})).as_deref(), Some("Question"));
        let steps = json!([{ "title": "read", "status": "done" }, { "title": "Build it", "status": "in_progress" }]);
        let step = |steps: String| told("update_steps", &json!({ "steps": steps }));
        assert_eq!(step(steps.to_string()).as_deref(), Some("Build it"));
        assert_eq!(step("[]".into()), None);
    }

    fn transcript(name: &str, records: &[serde_json::Value]) -> PathBuf {
        let path = crate::state_file(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: String = records.iter().map(|r| format!("{r}\n")).collect();
        std::fs::write(&path, lines).unwrap();
        path
    }

    #[test]
    fn the_last_tool_counts_and_a_thought_only_where_there_is_none() {
        let thought = json!({ "type": "PLANNER_RESPONSE", "thinking": "What now" });
        let call = |name: &str| json!({ "type": "PLANNER_RESPONSE", "tool_calls": [{ "name": name, "args": {} }] });
        let path = transcript("agy-thought.jsonl", std::slice::from_ref(&thought));
        assert_eq!(latest_activity(&path).as_deref(), Some("Thinking: What now"));
        let path = transcript(
            "agy-tool.jsonl",
            &[call("read_file"), call("finish"), thought, call("manage_task")],
        );
        assert_eq!(latest_activity(&path).as_deref(), Some("Finish"));
        assert_eq!(
            latest_activity(&path).as_deref(),
            Some("Finish"),
            "as it was remembered"
        );
        assert_eq!(latest_activity(Path::new("/nowhere/agy.jsonl")), None);
    }

    #[test]
    fn files_that_tools_touched_become_links_of_their_turn() {
        let touch = |name: &str, key: &str, path: &str| json!({ "type": "PLANNER_RESPONSE", "tool_calls": [{ "name": name, "args": { key: quoted(path) } }] });
        let records = [
            touch("read_file", "Path", "/repo/old.md"),
            json!({ "type": "USER_INPUT" }),
            touch("run_workflow", "ScriptPath", "/repo/flow.md"),
            touch("search_web", "query", "/repo/no.md"),
        ];
        let links = recent_tool_links(&transcript("agy-links.jsonl", &records));
        let mut told: Vec<_> = links.iter().map(|l| (l.target.as_str(), l.current_turn)).collect();
        told.sort_unstable();
        assert_eq!(told, [("/repo/flow.md", true), ("/repo/old.md", false)]);
        assert!(recent_tool_links(Path::new("/nowhere/agy.jsonl")).is_empty());
    }
}
