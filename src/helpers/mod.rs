//! Shared helper utilities: async primitives, crypto, validation, and serialization.

// Top-level modules
pub mod about;
pub mod async_utils;
pub mod capnp;
pub mod ffi_boundary;
pub mod hooks;
pub use crate::storage::migration;
pub mod network;
pub use crate::session::{epoch as session, phase as session_phase};
pub mod store_lock;
pub mod totp;
// Grouped modules
mod crypto;
mod platform;
pub mod sync;
pub mod validation;

// Re-exports to preserve existing import paths
pub use async_utils::{spawn, spawn_blocking};
pub use crypto::encryption;
pub use platform::{deep_link, qr, qr_scanner, share};
