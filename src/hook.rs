//! Compatibility for hooks cached by already-running CLIs. State now comes from files.
//! Exit immediately, without reading input or contacting the daemon.
pub fn run(_args: &[String]) {}
