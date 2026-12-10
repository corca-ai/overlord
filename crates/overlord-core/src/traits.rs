//! Core extension traits and OS-neutral domain types.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// Timing of the current or most recent agent turn (epoch milliseconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

/// A file path or web URL recently mentioned or touched by an agent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecentLink {
    /// `"file"` or `"url"`.
    pub kind: String,
    /// File path (relative to cwd or absolute) or `http(s)://` URL.
    pub target: String,
    /// Whether this link appeared since the most recent user message.
    #[serde(default)]
    pub current_turn: bool,
}

/// Abstract agent observation owned by core; adapters translate agent-specific
/// files or titles into this uniform model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub agent_id: Option<String>,
    pub state: Option<String>,
    pub state_at: Option<u64>,
    pub task: Option<Task>,
    pub activity: Option<String>,
    pub latest_request: Option<String>,
    pub latest_response: Option<String>,
    #[serde(default)]
    pub pending_questions: usize,
    #[serde(default)]
    pub recent_links: Vec<RecentLink>,
}

/// State transition emitted by core to `Notifier` extensions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateTransition {
    pub host: String,
    pub pane: String,
    pub agent: String,
    pub cwd: String,
    pub from: String,
    pub to: String,
    pub message: Option<String>,
    pub timestamp: u64,
}

/// OS-neutral process metadata exposed by `ProcessInspector`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: i32,
    pub ppid: i32,
    pub start_secs: u64,
    pub cwd: Option<String>,
    pub argv: Vec<String>,
}

/// Platform boundary for process inspection (macOS `libproc`/`sysctl` first).
pub trait ProcessInspector: Send + Sync {
    fn info(&self, pid: i32) -> Option<ProcessInfo>;
    fn children(&self, pid: i32) -> Vec<i32>;
    fn open_files(&self, pid: i32) -> Vec<PathBuf>;
}

/// Hot-path or external agent adapter translating pane processes into `Observation`.
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> &str;
    fn match_process(&self, pane: &str, proc_tree: &[ProcessInfo]) -> bool;
    fn observe(&self, pane: &str, proc_tree: &[ProcessInfo]) -> Observation;
}

/// Cold-path quota collector (compile-in or stateless CLI).
pub trait QuotaProvider: Send + Sync {
    fn id(&self) -> &str;
    fn collect(&self) -> Option<Value>;
}

/// Cold-path state-transition notifier (compile-in or stateless CLI).
pub trait Notifier: Send + Sync {
    fn id(&self) -> &str;
    fn notify(&self, event: &StateTransition) -> Result<(), String>;
}

/// Named host telemetry series (e.g. CPU, GPU, MEM).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricSeries {
    pub name: String,
    pub value: f64,
}

/// Hot-path host telemetry sampler.
pub trait MetricCollector: Send + Sync {
    fn id(&self) -> &str;
    fn sample(&self) -> Vec<MetricSeries>;
}
