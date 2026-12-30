//! The agents of all hosts as `overlord list` shows them, and the name and project of a pane.

pub mod cli;
mod label;
mod listing;

pub(crate) use label::Label;
