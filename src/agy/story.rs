//! What one step of an Antigravity transcript tells somebody who reads it.

use super::tool::format_agy_tool;
use serde_json::Value;

type Told = (&'static str, String, Option<String>);

fn request(content: &str) -> &str {
    let inner = content
        .split_once("<USER_REQUEST>")
        .map_or(content, |(_, request)| request);
    inner
        .split_once("</USER_REQUEST>")
        .map_or(inner, |(request, _)| request)
}

/// The steps after a response are the results of its calls, in the same order: a call is known
/// by the number of its result.
fn calls(v: &Value, step: u64) -> impl Iterator<Item = Told> {
    let calls = v["tool_calls"].as_array().map_or(&[][..], Vec::as_slice);
    (step + 1..).zip(calls).filter_map(|(result, call)| {
        let label = format_agy_tool(call["name"].as_str()?, &call["args"])?;
        Some(("tool", label, Some(result.to_string())))
    })
}

/// Nothing if the record is not a step of Antigravity's.
pub(crate) fn told(v: &Value) -> Option<Vec<Told>> {
    let step = v["step_index"].as_u64()?;
    let content = v["content"].as_str().unwrap_or_default();
    let words = |kind, text: &str| (!text.trim().is_empty()).then(|| (kind, text.to_string(), None));
    Some(match v["type"].as_str() {
        Some("USER_INPUT") => words("user", request(content)).into_iter().collect(),
        Some("PLANNER_RESPONSE") => words("text", content).into_iter().chain(calls(v, step)).collect(),
        _ => Vec::new(),
    })
}

/// The number of a step that is the result of a call and an error.
pub(crate) fn failure(v: &Value) -> Option<String> {
    let step = v["step_index"].as_u64().filter(|_| v["type"] == "GENERIC")?;
    let failed = v["status"] == "ERROR" || v["exit_code"].as_i64().is_some_and(|code| code != 0);
    failed.then(|| step.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_request_is_told_without_what_surrounds_it() {
        let asked = |content: &str| told(&json!({"step_index": 0, "type": "USER_INPUT", "content": content})).unwrap();
        let whole = "<USER_REQUEST>\nFix it\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nx\n</ADDITIONAL_METADATA>";
        assert_eq!(asked(whole)[0].1.trim(), "Fix it");
        assert_eq!(asked("<USER_REQUEST>\nFix")[0].1.trim(), "Fix", "the end was cut off");
        assert_eq!(asked("Fix it")[0].1, "Fix it");
        assert!(asked("<USER_REQUEST>\n</USER_REQUEST>").is_empty());
    }

    #[test]
    fn calls_are_known_by_the_steps_of_their_results() {
        let call = |name: &str| json!({"name": name, "args": {"Path": "\"/r/a.rs\""}});
        let response = json!({"step_index": 4, "type": "PLANNER_RESPONSE", "thinking": "hm", "content": "Look",
            "tool_calls": [call("read_file"), call("manage_task"), call("edit_file")]});
        let want = [
            ("text", "Look".to_string(), None),
            ("tool", "Read a.rs".to_string(), Some("5".to_string())),
            ("tool", "Edit a.rs".to_string(), Some("7".to_string())),
        ];
        assert_eq!(told(&response).unwrap(), want);
        assert_eq!(told(&json!({"type": "assistant"})), None);
    }

    #[test]
    fn a_result_fails_by_its_status_or_its_exit_code() {
        let result = |status: &str, code: Value| {
            failure(&json!({"step_index": 7, "type": "GENERIC", "status": status, "exit_code": code}))
        };
        assert_eq!(result("ERROR", Value::Null).as_deref(), Some("7"));
        assert_eq!(result("DONE", json!(1)).as_deref(), Some("7"));
        assert_eq!(result("DONE", json!(0)), None);
        assert_eq!(result("RUNNING", Value::Null), None);
    }
}
