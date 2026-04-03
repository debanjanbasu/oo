//! Shared helper utilities: async primitives, crypto, validation, and serialization.

// Top-level modules
pub mod async_utils;
pub mod capnp;
pub mod chat;
pub mod chat_hooks;
pub mod hooks;
pub mod migration;
pub mod network;
pub mod session;
pub mod store_lock;
pub mod totp;

// Grouped modules
mod crypto;
mod platform;
pub mod sync;
pub mod validation;

// Re-exports to preserve existing import paths
pub use async_utils::{spawn, spawn_blocking};
pub use crypto::{auth, biometric, encryption, pairing};
pub use platform::{deep_link, qr, qr_scanner, share};
pub use sync::{automerge, sync_status};
pub use validation::{login_signup, post_register};
