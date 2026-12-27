//! Agents that work together: who they are to each other, and how they write to one another.

pub mod cli;
mod help;
mod inbox;
mod label;
mod listing;

pub(crate) use inbox::{Inboxes, Live, MAX_TEXT, Outcome, Owner, Receipt, Waiter};
pub(crate) use label::{Label, is_name, mark_duplicates};
