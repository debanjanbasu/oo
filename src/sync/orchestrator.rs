//! Event nudges for background tasks and startup retry wakeups.
//!
//! `NETWORK_CHANGED` fires on Veilid attachment changes.
//! `APP_ACTIVITY_CHANGED` fires on native lifecycle/deep-link callbacks.
//! Startup retry waits listen to both so retries can wake early.

use tokio::sync::Notify;

/// Notification signal for network state changes.
/// Fired by `handle_attachment` in `veilid/core/updates.rs`.
pub static NETWORK_CHANGED: Notify = Notify::const_new();

/// Notification signal for app activity/lifecycle nudges.
pub static APP_ACTIVITY_CHANGED: Notify = Notify::const_new();
