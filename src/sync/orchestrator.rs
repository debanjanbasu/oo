//! Network-status change notification for background tasks.
//!
//! Wraps a `tokio::sync::Notify` that fires on every attachment state change.
//! Background tasks (trainer) use this to wake and re-evaluate conditions
//! instead of polling on a timer.

use tokio::sync::Notify;

/// Notification signal for network state changes.
/// Fired by `handle_attachment` in `veilid/core/updates.rs`.
pub static NETWORK_CHANGED: Notify = Notify::const_new();
