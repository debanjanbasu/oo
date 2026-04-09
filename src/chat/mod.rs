//! Chat module: conversation lifecycle, contacts, signals, local storage, hooks.

pub mod chat_helpers;
pub mod contact;
pub mod conversation;
pub mod feed;
pub mod hooks;
pub mod invite;
pub mod local_store;
pub mod manager;
pub mod manifest;
pub mod record;
pub mod signal;
pub mod watcher;

mod record_hydration;
mod record_sync;
mod signal_wire;
