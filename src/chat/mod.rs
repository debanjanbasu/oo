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

mod record_hydration;
mod record_sync;

// Re-exports for backward compatibility — callers can still use
// `crate::chat::conversation`, `crate::chat::contact`, etc.
pub use models::{contact, conversation, feed, manifest};
pub use storage as local_store;
