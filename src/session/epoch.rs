//! Session epoch guard for stale async task cancellation.
//!
//! Every login/logout/admit increments the global epoch. Async tasks capture
//! the epoch at spawn time and check it before writing to global signals,
//! preventing old futures from corrupting state after a session change.
//!
//! [`SessionGuard`] provides cooperative cancellation via a `watch` channel
//! that fires when the epoch advances.
//!
//! **WASM compatibility note**: `watch::Sender::subscribe()` on the
//! single-threaded WASM runtime may return a receiver whose `borrow()` still
//! reflects the channel's *initial* value rather than the most recently sent
//! value. Therefore `is_current()` compares against the global atomic instead
//! of the watch receiver, and `spawn_session_scoped` marks the receiver as
//! seen before selecting on `changed()`.

use std::{
    future::Future,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::watch;

use crate::helpers;

static SESSION_EPOCH: AtomicU64 = AtomicU64::new(0);

static SESSION_TX: OnceLock<watch::Sender<u64>> = OnceLock::new();

fn session_tx() -> &'static watch::Sender<u64> {
    SESSION_TX.get_or_init(|| watch::channel(0).0)
}

/// Returns the current session epoch.
pub fn current_epoch() -> u64 {
    SESSION_EPOCH.load(Ordering::SeqCst)
}

/// Increments the session epoch, invalidating all prior epoch captures.
/// Also notifies all [`SessionGuard`] holders via the watch channel.
/// Returns the new epoch value.
pub fn advance_epoch() -> u64 {
    let next = SESSION_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    if session_tx().send(next).is_err() {
        // No active receivers; this is fine during early startup or teardown.
    }
    next
}

/// Returns `true` if the given epoch matches the current session epoch.
pub fn is_current(epoch: u64) -> bool {
    epoch == SESSION_EPOCH.load(Ordering::SeqCst)
}

/// Cooperative session guard — captures epoch at creation.
///
/// Cloning shares the same epoch snapshot, so both copies track the same
/// session lifetime.
#[derive(Clone)]
pub struct SessionGuard {
    epoch: u64,
    rx: watch::Receiver<u64>,
}

impl SessionGuard {
    /// Capture the current epoch. The guard is "current" until [`advance_epoch`]
    /// is called.
    #[must_use]
    pub fn capture() -> Self {
        let epoch = current_epoch();
        let mut rx = session_tx().subscribe();
        // Mark the current value as seen so `changed()` only fires on *future*
        // sends, not on the stale initial value that WASM subscribe returns.
        rx.borrow_and_update();
        Self { epoch, rx }
    }

    /// Returns `true` if the session has not changed since capture.
    ///
    /// Compares against the global atomic rather than the watch receiver
    /// because `subscribe()` on WASM may return a receiver with a stale value.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.epoch == SESSION_EPOCH.load(Ordering::SeqCst)
    }

    /// Execute `f` only if the guard is still current. Returns whether `f` ran.
    pub fn commit(&self, f: impl FnOnce()) -> bool {
        if self.is_current() {
            f();
            true
        } else {
            false
        }
    }
}

/// Spawns an async task that is canceled cooperatively when the session changes.
pub fn spawn_session_scoped<F>(future: F)
where
    F: Future<Output = ()> + 'static,
{
    let guard = SessionGuard::capture();
    helpers::spawn(async move {
        tokio::select! {
            () = future => {}
            changed = async {
                let mut rx = guard.rx;
                rx.changed().await
            } => {
                if changed.is_err() {
                    // Sender dropped during shutdown; treat as cancellation.
                }
            }
        }
    });
}
