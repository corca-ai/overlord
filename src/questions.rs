//! Read-only tracking of Codex questions that can remain open while work continues.
use crate::file_state::short_tool_name;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

const OPEN: &str = "<send_user_message_question_reply>";
const CLOSE: &str = "</send_user_message_question_reply>";
const HISTORY: u64 = 32 * 1024 * 1024;
const RECORD: usize = 1024 * 1024;
const REMEMBER: usize = 256;

fn question_tool(name: &str) -> bool {
    matches!(
        short_tool_name(name),
        "request_user_input_async" | "request_user_input" | "send_user_message" | "AskUserQuestion"
    )
}
fn reply_items(text: &str) -> Option<Vec<Value>> {
    let body = text.trim().strip_prefix(OPEN)?.split_once(CLOSE)?.0;
    serde_json::from_str::<Vec<Value>>(body.trim()).ok()
}
/// A recognized but malformed control envelope never becomes a visible request.
pub fn reply_text(text: &str) -> Option<Option<String>> {
    if !text.trim().starts_with(OPEN) {
        return None;
    }
    let answers = reply_items(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| item["answer"].as_str().map(String::from))
        .collect::<Vec<_>>();
    let text = answers.join(" · ");
    Some((!text.trim().is_empty()).then_some(text))
}
fn reply_id(item: &Value) -> Option<(String, usize)> {
    let value = if let Some(s) = item["questionItemId"].as_str() {
        serde_json::from_str::<Value>(s).ok()?
    } else {
        item["questionItemId"].clone()
    };
    let parts = value.as_array()?;
    if !question_tool(parts.first()?.as_str()?) {
        return None;
    }
    let id = parts.get(1)?.as_str()?;
    if id.is_empty() || id.len() > 512 {
        return None;
    }
    Some((id.into(), usize::try_from(parts.get(2)?.as_u64()?).ok()?))
}
fn decoded(value: &Value) -> Option<Value> {
    if let Some(text) = value.as_str() {
        serde_json::from_str(text).ok()
    } else {
        Some(value.clone())
    }
}
fn texts(content: &Value) -> Vec<&str> {
    if let Some(s) = content.as_str() {
        return vec![s];
    }
    content
        .as_array()
        .map(|blocks| blocks.iter().filter_map(|b| b["text"].as_str()).collect())
        .unwrap_or_default()
}
fn question_choices(questions: &[Value]) -> HashMap<usize, HashSet<String>> {
    questions
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let options = q["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().or_else(|| o["label"].as_str()))
                .map(|s| s.trim().to_lowercase())
                .collect();
            (i, options)
        })
        .collect()
}
fn question_prompts(questions: &[Value]) -> HashMap<usize, String> {
    questions
        .iter()
        .enumerate()
        .filter_map(|(i, q)| {
            let text = q["question"].as_str().or_else(|| q["title"].as_str())?.trim();
            (!text.is_empty()).then(|| (i, text.to_string()))
        })
        .collect()
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    indices: HashSet<usize>,
    choices: HashMap<usize, HashSet<String>>,
    #[serde(default)]
    prompts: HashMap<usize, String>,
    asynchronous: bool,
    turn: Option<String>,
}
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Questions {
    pending: HashMap<String, Pending>,
    resolved: VecDeque<String>,
    early_answers: VecDeque<(String, usize)>,
    turn: Option<String>,
}
impl Questions {
    pub fn count(&self) -> usize {
        self.pending.values().map(|q| q.indices.len()).sum()
    }
    /// Those that outlive the turn they were asked in.
    pub fn count_lasting(&self) -> usize {
        let lasting = self.pending.values().filter(|q| q.asynchronous);
        lasting.map(|q| q.indices.len()).sum()
    }
    pub fn first_prompt(&self) -> Option<&str> {
        let (lasting, others): (Vec<_>, Vec<_>) = self.pending.values().partition(|q| q.asynchronous);
        lasting.into_iter().chain(others).find_map(|q| {
            let min_idx = q.indices.iter().min()?;
            q.prompts.get(min_idx).map(String::as_str)
        })
    }
    fn resolve(&mut self, id: String) {
        self.pending.remove(&id);
        if !self.resolved.contains(&id) {
            self.resolved.push_back(id);
        }
        while self.resolved.len() > REMEMBER {
            self.resolved.pop_front();
        }
    }
    fn answer(&mut self, id: String, index: usize) {
        if let Some(question) = self.pending.get_mut(&id) {
            question.indices.remove(&index);
            if question.indices.is_empty() {
                self.resolve(id);
            }
        } else if !self.resolved.contains(&id) {
            if !self.early_answers.contains(&(id.clone(), index)) {
                self.early_answers.push_back((id, index));
            }
            while self.early_answers.len() > REMEMBER {
                self.early_answers.pop_front();
            }
        }
    }
    pub fn observe(&mut self, v: &Value) {
        if v["isSidechain"] == true {
            return;
        }
        let p = &v["payload"];
        match v["type"].as_str() {
            Some("event_msg") => self.observe_event_msg(p),
            Some("response_item") => self.observe_response_item(p),
            Some("assistant") => self.observe_claude_assistant(&v["message"]["content"]),
            Some("user") => self.observe_claude_user(&v["message"]["content"]),
            _ => {}
        }
    }
    fn resolve_blocking(&mut self) {
        let ids: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, q)| !q.asynchronous)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.resolve(id);
        }
    }
    fn observe_claude_assistant(&mut self, content: &Value) {
        let Some(blocks) = content.as_array() else { return };
        for b in blocks.iter().filter(|b| b["type"] == "tool_use") {
            let (Some(name), Some(id)) = (b["name"].as_str(), b["id"].as_str()) else {
                continue;
            };
            if short_tool_name(name) != "AskUserQuestion" || !self.can_track_call(name, id) {
                continue;
            }
            let Some(questions) = b["input"]["questions"].as_array().filter(|q| !q.is_empty()) else {
                continue;
            };
            let indices = self.pending_indices(id, questions.len());
            if indices.is_empty() {
                self.resolve(id.into());
                continue;
            }
            self.pending.insert(
                id.into(),
                Pending {
                    indices,
                    choices: question_choices(questions),
                    prompts: question_prompts(questions),
                    asynchronous: false,
                    turn: self.turn.clone(),
                },
            );
        }
    }
    fn observe_claude_user(&mut self, content: &Value) {
        if let Some(blocks) = content.as_array() {
            let mut had_result = false;
            for b in blocks.iter().filter(|b| b["type"] == "tool_result") {
                had_result = true;
                if let Some(id) = b["tool_use_id"].as_str().filter(|id| self.pending.contains_key(*id)) {
                    self.resolve(id.into());
                }
            }
            if !had_result {
                self.resolve_blocking();
            }
        } else if content.is_string() {
            self.resolve_blocking();
        }
    }
    fn observe_event_msg(&mut self, p: &Value) {
        match p["type"].as_str() {
            Some("task_started") => self.observe_task_started(p),
            Some("turn_aborted") => self.observe_turn_aborted(p),
            Some("user_message") => self.observe_user_content(&p["message"]),
            Some("item_completed") if p["item"]["type"] == "UserMessage" => {
                self.observe_user_content(&p["item"]["content"]);
            }
            _ => {}
        }
    }
    fn observe_response_item(&mut self, p: &Value) {
        match p["type"].as_str() {
            Some("function_call" | "custom_tool_call") => self.observe_tool_call(p),
            Some("function_call_output" | "custom_tool_call_output") => self.observe_tool_output(p),
            Some("message") if p["role"] == "user" => self.observe_user_content(&p["content"]),
            _ => {}
        }
    }
    fn observe_task_started(&mut self, p: &Value) {
        let next = p["turn_id"].as_str();
        if next.is_some() && self.turn.as_deref() != next {
            let ids = self.pending.keys().cloned().collect::<Vec<_>>();
            for id in ids {
                self.resolve(id);
            }
        }
        self.turn = next.map(String::from);
    }
    fn observe_turn_aborted(&mut self, p: &Value) {
        let turn = p["turn_id"].as_str();
        let ids = self
            .pending
            .iter()
            .filter(|(_, q)| turn.is_none() || q.turn.as_deref() == turn)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.resolve(id);
        }
    }
    fn can_track_call(&self, name: &str, id: &str) -> bool {
        question_tool(name)
            && !id.is_empty()
            && id.len() <= 512
            && !self.resolved.iter().any(|s| s == id)
            && !self.pending.contains_key(id)
    }
    fn pending_indices(&self, id: &str, count: usize) -> HashSet<usize> {
        (0..count.min(16))
            .filter(|i| !self.early_answers.iter().any(|(call, index)| call == id && index == i))
            .collect()
    }
    fn observe_tool_call(&mut self, p: &Value) {
        let (Some(name), Some(id)) = (p["name"].as_str(), p["call_id"].as_str()) else {
            return;
        };
        if !self.can_track_call(name, id) {
            return;
        }
        let args = decoded(p.get("arguments").or_else(|| p.get("input")).unwrap_or(&Value::Null));
        let Some(questions) = args
            .as_ref()
            .and_then(|a| a["questions"].as_array())
            .filter(|q| !q.is_empty())
        else {
            return;
        };
        let indices = self.pending_indices(id, questions.len());
        if indices.is_empty() {
            return self.resolve(id.into());
        }
        self.pending.insert(
            id.into(),
            Pending {
                indices,
                choices: question_choices(questions),
                prompts: question_prompts(questions),
                asynchronous: short_tool_name(name) != "request_user_input",
                turn: self.turn.clone(),
            },
        );
    }
    fn observe_tool_output(&mut self, p: &Value) {
        let Some(id) = p["call_id"].as_str().filter(|id| self.pending.contains_key(*id)) else {
            return;
        };
        // Async tools return {accepted:true} immediately, before the user answers.
        let output = decoded(&p["output"]);
        let rejected = output.as_ref().is_some_and(|o| {
            o["accepted"] == false
                || o.get("error").is_some_and(|e| !e.is_null())
                || matches!(o["status"].as_str(), Some("cancelled" | "canceled" | "dismissed"))
        });
        let answered = output
            .as_ref()
            .is_some_and(|o| o.get("answers").is_some_and(|a| !a.is_null()));
        if self
            .pending
            .get(id)
            .is_some_and(|q| !q.asynchronous || rejected || answered)
        {
            self.resolve(id.into());
        }
    }
    fn observe_user_content(&mut self, content: &Value) {
        for text in texts(content) {
            // The TUI can submit a picked option as ordinary user text,
            // without a question-reply envelope. Resolve only one exact,
            // unambiguous option match; unrelated steering leaves questions open.
            let normalized = text.trim().to_lowercase();
            let matches = self
                .pending
                .iter()
                .flat_map(|(id, q)| {
                    q.indices
                        .iter()
                        .filter(|i| q.choices.get(i).is_some_and(|c| c.contains(&normalized)))
                        .map(|i| (id.clone(), *i))
                })
                .collect::<Vec<_>>();
            if matches.len() == 1 {
                let (id, index) = &matches[0];
                self.answer(id.clone(), *index);
            }
            for item in reply_items(text).unwrap_or_default() {
                if let Some((id, index)) = reply_id(&item) {
                    self.answer(id, index);
                }
            }
        }
    }
    fn observe_history_line(&mut self, line: &[u8]) {
        const MARKERS: &[&str] = &[
            "function_call",
            "custom_tool_call",
            OPEN,
            "\"user\"",
            "\"user_message\"",
            "UserMessage",
            "\"task_started\"",
            "\"turn_aborted\"",
        ];
        let Ok(text) = std::str::from_utf8(line) else {
            return;
        };
        if MARKERS.iter().any(|s| text.contains(s))
            && let Ok(value) = serde_json::from_slice(line)
        {
            self.observe(&value);
        }
    }
    /// Restore open questions even if both their call and the user's answer
    /// precede the 4 MiB state tail. No full-file scans or repeated rescanning.
    pub fn from_history(file: &mut File, len: u64) -> io::Result<Self> {
        let start = len.saturating_sub(HISTORY);
        file.seek(SeekFrom::Start(start))?;
        let mut reader = BufReader::new(file.take(len - start));
        if start > 0 {
            reader.skip_until(b'\n')?;
        }
        let mut questions = Self::default();
        let mut line = Vec::new();
        loop {
            line.clear();
            let n = (&mut reader).take((RECORD + 1) as u64).read_until(b'\n', &mut line)?;
            if n == 0 {
                break;
            }
            if line.last() != Some(&b'\n') {
                reader.skip_until(b'\n')?;
                continue;
            }
            if line.len() <= RECORD {
                questions.observe_history_line(&line);
            }
        }
        Ok(questions)
    }
}

#[cfg(test)]
#[path = "questions_tests.rs"]
mod tests;
