//! Temporary, viewer-owned real PTY sizes. Mutations require the protected POST
//! endpoint; merely opening an SSE GET never changes the user's tmux layout.
mod geometry;
mod layout;
mod registry;
mod resize;
mod restore;
#[cfg(test)]
mod tests;

pub use layout::{Create, create, move_pane};
pub use registry::{Viewer, is_active, target};
pub use resize::{Resize, resize, run_prefix_command};
pub use restore::recover;
