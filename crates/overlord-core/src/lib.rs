//! Minimal core contracts for Overlord extensions: traits, JSON manifests,
//! secret-isolated configuration, stateless CLI execution, and file-drop state.

pub mod config;
pub mod manifest;
pub mod runner;
pub mod traits;

#[cfg(test)]
mod tests;

pub use config::{
    ExtSecrets, ExtensionEntry, ExtensionsConfig, LoadedExtension, PublicExtension, discover_extensions,
    load_extensions_config, load_secrets, save_extensions_config, save_secrets, write_atomic,
};
pub use manifest::{API_VERSION, ConfigFieldSpec, ConfigFieldType, ExtensionKind, ExtensionManifest, check_requires};
pub use runner::{DEFAULT_MAX_STDOUT, kill_process_group, read_file_drop, run_cli};
pub use traits::{
    AgentAdapter, MetricCollector, MetricSeries, Notifier, Observation, ProcessInfo, ProcessInspector, QuotaProvider,
    RecentLink, StateTransition, Task,
};
