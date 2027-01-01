//! What an agent said and did, read from its transcript for somebody who looks at it. Nothing
//! is kept between two questions: each names the place where the last answer ended.

use super::UNIT;
use super::activity::tool_labels;
use super::earlier::is_bloat_record;
use super::parse::{assistant_raw_text, request_prefix, timestamp, user_request};
use serde::Serialize;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Result, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// How much of the file is in memory at once.
const WINDOW: u64 = UNIT / 4;
/// The most that one answer reads, however little it finds there.
const BUDGET: u64 = 4 * UNIT;
/// A reader further behind than this gets the end of the transcript instead.
const BEHIND: u64 = UNIT;
/// An answer is long enough with this many entries.
const ENOUGH: usize = 60;
const LONGEST_TEXT: usize = 8_000;

#[derive(Clone, Copy)]
pub enum From {
    End,
    After(u64),
    Before(u64),
}

#[derive(Serialize)]
struct Entry {
    /// Where its record begins.
    pos: u64,
    at: Option<u64>,
    kind: &'static str,
    text: String,
    /// What a failure names a tool by.
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
}

#[derive(Default, Serialize)]
pub struct Page {
    /// Tells one transcript from another.
    log: String,
    start: u64,
    end: u64,
    entries: Vec<Entry>,
    failed: Vec<String>,
}

fn clip(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(LONGEST_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.into(),
    }
}

/// The ID of a tool whose result is an error.
fn failures(v: &Value) -> Vec<String> {
    let (p, m) = (&v["payload"], &v["message"]);
    let id = |v: &Value| v.as_str().map(String::from);
    if p["type"] == "custom_tool_call_output" {
        let said = p["output"][0]["text"].as_str().unwrap_or_default();
        let failed = said.starts_with("Script failed") || said.starts_with("Script error");
        return id(&p["call_id"]).filter(|_| failed).into_iter().collect();
    }
    if m["role"] == "toolResult" {
        return id(&m["toolCallId"])
            .filter(|_| m["isError"] == true)
            .into_iter()
            .collect();
    }
    let blocks = m["content"].as_array().map_or(&[][..], Vec::as_slice);
    let failed = blocks.iter().filter(|b| b["is_error"] == true);
    failed.filter_map(|b| id(&b["tool_use_id"])).collect()
}

/// A request as it was written, if it is known to be all there is in the record.
fn whole_request(v: &Value, short: String) -> String {
    let content = [&v["payload"]["content"], &v["message"]["content"]]
        .into_iter()
        .find(|c| !c.is_null());
    let text = match content {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Array(blocks)) if blocks.len() == 1 => blocks[0]["text"].as_str(),
        _ => None,
    };
    text.filter(|t| {
        request_prefix(t).as_deref() == Some(&short) && t.split_whitespace().next() == short.split_whitespace().next()
    })
    .map_or(short.clone(), clip)
}

fn told_by(v: &Value) -> Vec<(&'static str, String, Option<String>)> {
    if let Some(mut told) = crate::agy::story::told(v) {
        told.iter_mut().for_each(|(_, text, _)| *text = clip(text));
        return told;
    }
    if let Some(request) = user_request(v) {
        return vec![("user", whole_request(v, request), None)];
    }
    let said = assistant_raw_text(v, true).map(|text| clip(&text)).unwrap_or_default();
    // Codex tells its user something by a tool.
    let briefing = !said.is_empty() && v["payload"]["type"] == "function_call";
    let calls = if briefing { Vec::new() } else { tool_labels(v) };
    let words = (!said.is_empty()).then_some(("text", said, None));
    let tools = calls.into_iter().map(|(id, label)| ("tool", label, id));
    words.into_iter().chain(tools).collect()
}

impl Page {
    fn add(&mut self, pos: u64, line: &[u8]) {
        if is_bloat_record(line) {
            return;
        }
        let Ok(v) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        // Codex's events repeat what its responses say, and another agent's words are not this one's.
        if v["type"] == "event_msg" || v["isSidechain"] == true {
            return;
        }
        self.failed.extend(failures(&v));
        self.failed.extend(crate::agy::story::failure(&v));
        let at = v["timestamp"]
            .as_str()
            .or(v["created_at"].as_str())
            .and_then(timestamp)
            .or(v["timestamp"].as_u64());
        let told = told_by(&v).into_iter();
        self.entries.extend(told.map(|(kind, text, id)| Entry {
            pos,
            at,
            kind,
            text,
            id,
        }));
    }

    fn add_lines(&mut self, mut pos: u64, lines: &[u8]) {
        for line in lines.split_inclusive(|&b| b == b'\n') {
            self.add(pos, line);
            pos += line.len() as u64;
        }
    }

    /// Puts an earlier part of the same transcript before this one.
    fn prepend(&mut self, mut earlier: Page) {
        earlier.entries.append(&mut self.entries);
        self.entries = earlier.entries;
        self.failed.append(&mut earlier.failed);
    }
}

fn read_range(f: &mut File, start: u64, end: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity((end - start) as usize);
    f.seek(SeekFrom::Start(start))?;
    f.take(end - start).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Where the last whole line ends.
fn whole(bytes: &[u8]) -> usize {
    bytes.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1)
}

fn forward(f: &mut File, start: u64, len: u64) -> Result<Page> {
    let bytes = read_range(f, start, len)?;
    let last = whole(&bytes);
    let mut page = Page {
        start,
        end: start + last as u64,
        ..Page::default()
    };
    page.add_lines(start, &bytes[..last]);
    Ok(page)
}

/// A record that is larger than the window is passed over.
fn backward(f: &mut File, end: u64) -> Result<Page> {
    let mut page = Page {
        start: end,
        end,
        ..Page::default()
    };
    let floor = end.saturating_sub(BUDGET);
    let mut ended = false;
    while page.start > floor && page.entries.len() < ENOUGH {
        let (stop, start) = (page.start, page.start.saturating_sub(WINDOW));
        let bytes = read_range(f, start, stop)?;
        let first = match bytes.iter().position(|&b| b == b'\n') {
            _ if start == 0 => 0,
            Some(at) if at + 1 < bytes.len() => at + 1,
            _ => 0,
        };
        let last = whole(&bytes);
        if last > 0 && !std::mem::replace(&mut ended, true) {
            page.end = start + last as u64;
        }
        let mut part = Page::default();
        if first < last {
            part.add_lines(start + first as u64, &bytes[first..last]);
        }
        page.prepend(part);
        page.start = start + first as u64;
    }
    Ok(page)
}

/// `log` is the transcript that `from` is a place in.
pub fn read(path: &Path, log: &str, from: From) -> Result<Page> {
    let mut f = File::open(path)?;
    let meta = f.metadata()?;
    let (len, name) = (meta.len(), meta.ino().to_string());
    let from = if log == name { from } else { From::End };
    let page = match from {
        From::After(at) if at <= len && len - at <= BEHIND => forward(&mut f, at, len),
        From::Before(at) => backward(&mut f, at.min(len)),
        _ => backward(&mut f, len),
    }?;
    Ok(Page { log: name, ..page })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn lines(records: &[Value]) -> String {
        records.iter().map(|v| format!("{v}\n")).collect()
    }

    fn said(text: &str) -> Value {
        json!({"type":"assistant","timestamp":"2026-12-04T01:00:00Z","message":{"role":"assistant","content":[{"type":"text","text":text}]}})
    }

    fn told(page: &Page) -> Vec<(&str, &str)> {
        page.entries.iter().map(|e| (e.kind, e.text.as_str())).collect()
    }

    fn written(name: &str, text: &str) -> std::path::PathBuf {
        let path = crate::state_file(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn claude_says_and_does_things_and_some_fail() {
        let long = format!("Fix it\n{}", "now ".repeat(100).trim());
        let path = written(
            "story-claude",
            &lines(&[
                json!({"type":"user","message":{"role":"user","content":long}}),
                json!({"type":"assistant","message":{"role":"assistant","stop_reason":"tool_use","content":[
                    {"type":"thinking","thinking":"hm"},
                    {"type":"text","text":"First\nthe tests."},
                    {"type":"tool_use","id":"a","name":"Bash","input":{"command":"cargo test"}},
                    {"type":"tool_use","id":"b","name":"Read","input":{"file_path":"/r/main.rs"}}]}}),
                json!({"type":"user","toolUseResult":"x","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"a","is_error":true,"content":"no"}]}}),
                json!({"type":"assistant","isSidechain":true,"message":{"role":"assistant","content":[{"type":"text","text":"not it"}]}}),
            ]),
        );
        let page = read(&path, "", From::End).unwrap();
        let want = [
            ("user", long.as_str()),
            ("text", "First\nthe tests."),
            ("tool", "Run: cargo test"),
            ("tool", "Read main.rs"),
        ];
        assert_eq!(told(&page), want);
        assert_eq!((page.start, page.failed), (0, vec!["a".to_string()]));
        assert_eq!(page.entries[2].id.as_deref(), Some("a"));
    }

    #[test]
    fn codex_is_not_told_twice() {
        let message = json!({"type":"message","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"Half done"}]});
        let path = written(
            "story-codex",
            &lines(&[
                json!({"type":"event_msg","payload":{"type":"agent_message","message":"Half done"}}),
                json!({"type":"response_item","payload":message}),
                json!({"type":"response_item","payload":{"type":"reasoning","summary":[{"text":"hm"}]}}),
                json!({"type":"response_item","payload":{"type":"custom_tool_call","call_id":"c","name":"exec","input":"text(await tools.exec_command({cmd:\"ls\"}))"}}),
                json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"c","output":[{"type":"input_text","text":"Script failed\n"}]}}),
                json!({"type":"response_item","payload":{"type":"function_call","name":"send_message_to_user_async","arguments":"{\"message\":\"Look\"}"}}),
            ]),
        );
        let page = read(&path, "", From::End).unwrap();
        assert_eq!(
            told(&page),
            [("text", "Half done"), ("tool", "Run: ls"), ("text", "Look")]
        );
        assert_eq!(page.failed, ["c"]);
    }

    #[test]
    fn antigravity_tells_its_steps() {
        let path = written(
            "story-agy",
            &lines(&[
                json!({"step_index":0,"type":"USER_INPUT","created_at":"2026-12-04T01:00:00Z","content":"<USER_REQUEST>\nGo\n</USER_REQUEST>"}),
                json!({"step_index":1,"type":"PLANNER_RESPONSE","tool_calls":[{"name":"run_command","args":{"CommandLine":"\"ls\""}}]}),
                json!({"step_index":2,"type":"GENERIC","status":"DONE","exit_code":2,"content":"no"}),
                json!({"step_index":3,"type":"SYSTEM_MESSAGE","content":"not for the reader"}),
            ]),
        );
        let page = read(&path, "", From::End).unwrap();
        assert_eq!(told(&page), [("user", "Go"), ("tool", "Run: ls")]);
        assert_eq!(page.entries[1].id.as_ref(), page.failed.first());
        assert!(page.entries[0].at.is_some());
    }

    #[test]
    fn a_reader_goes_on_where_the_last_answer_ended() {
        let path = written("story-grows", &lines(&[said("one")]));
        let first = read(&path, "", From::End).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        let more = lines(&[said("two"), said("three")]);
        f.write_all(&more.as_bytes()[..more.len() - 5]).unwrap();
        let next = read(&path, &first.log, From::After(first.end)).unwrap();
        assert_eq!(
            (next.start, told(&next)),
            (first.end, vec![("text", "two")]),
            "half a line waits"
        );
        f.write_all(&more.as_bytes()[more.len() - 5..]).unwrap();
        assert_eq!(
            told(&read(&path, &first.log, From::After(next.end)).unwrap()),
            [("text", "three")]
        );
        let other = read(&path, "another", From::After(next.end)).unwrap();
        assert_eq!(
            (other.start, other.entries.len()),
            (0, 3),
            "a place in another transcript means nothing"
        );
        let many = lines(&vec![said(&"x".repeat(900)); BEHIND as usize / 450]);
        f.write_all(many.as_bytes()).unwrap();
        let late = read(&path, &first.log, From::After(0)).unwrap();
        assert!(late.start > 0, "too far behind");
        let end = path.metadata().unwrap().len();
        f.write_all("x".repeat(WINDOW as usize * 2).as_bytes()).unwrap();
        let page = read(&path, "", From::End).unwrap();
        assert_eq!(page.end, end, "it ends before what is still written");
    }

    #[test]
    fn a_long_transcript_is_read_from_its_end_piece_by_piece() {
        let mut records: Vec<_> = (0..200).map(|i| said(&format!("{i} {}", "x".repeat(900)))).collect();
        records.insert(150, said(&"y".repeat(WINDOW as usize * 2)));
        let path = written("story-long", &lines(&records));
        let mut page = read(&path, "", From::End).unwrap();
        assert!((ENOUGH..200).contains(&page.entries.len()) && page.end == path.metadata().unwrap().len());
        while page.start > 0 {
            let earlier = read(&path, &page.log, From::Before(page.start)).unwrap();
            assert!(earlier.start < page.start);
            page.start = earlier.start;
            page.prepend(earlier);
        }
        let numbers: Vec<_> = told(&page)
            .iter()
            .map(|(_, text)| text.split(' ').next().unwrap().to_string())
            .collect();
        assert_eq!(
            numbers,
            (0..200).map(|i| i.to_string()).collect::<Vec<_>>(),
            "each once, without the huge one"
        );
    }

    #[test]
    fn a_long_answer_is_cut() {
        assert_eq!(clip(&"가".repeat(LONGEST_TEXT + 1)).chars().count(), LONGEST_TEXT + 1);
        assert_eq!(clip(" a\n"), "a");
    }
}
