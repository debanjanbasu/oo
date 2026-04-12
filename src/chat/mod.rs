//! Chat module: conversation lifecycle, contacts, signals, local storage, hooks.

pub mod chat_helpers;
pub mod hooks;
pub mod invite;
pub mod manager;
pub mod models;
pub mod record;
pub mod signal;
pub mod storage;
pub mod watcher;

// Convenience re-exports for ergonomic `crate::chat::{conversation, contact, ...}` paths.
pub use models::{contact, conversation, feed, manifest};
pub use storage as local_store;
