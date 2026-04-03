//! Session epoch guard for stale async task cancellation.
//!
//! Every login/logout/admit increments the global epoch. Async tasks capture
//! the epoch at spawn time and check it before writing to global signals,
//! preventing old futures from corrupting state after a session change.

use std::sync::atomic::{AtomicU64, Ordering};

static SESSION_EPOCH: AtomicU64 = AtomicU64::new(0);

/// Returns the current session epoch.
pub fn current_epoch() -> u64 {
    SESSION_EPOCH.load(Ordering::SeqCst)
}

/// Increments the session epoch, invalidating all prior epoch captures.
/// Returns the new epoch value.
pub fn advance_epoch() -> u64 {
    SESSION_EPOCH.fetch_add(1, Ordering::SeqCst) + 1
}

/// Returns `true` if the given epoch matches the current session epoch.
pub fn is_current(epoch: u64) -> bool {
    epoch == SESSION_EPOCH.load(Ordering::SeqCst)
}
