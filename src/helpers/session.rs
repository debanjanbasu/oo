//! Session epoch guard for stale async task cancellation.
//!
//! Every login/logout/admit increments the global epoch. Async tasks capture
//! the epoch at spawn time and check it before writing to global signals,
//! preventing old futures from corrupting state after a session change.
//!
//! [`SessionGuard`] provides cooperative cancellation via a `watch` channel
//! that fires when the epoch advances. [`spawn_session_scoped`] wraps a future
//! so it auto-cancels on session change.

use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};

use tokio::sync::watch;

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
    let _ = session_tx().send(next);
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
        Self {
            epoch: current_epoch(),
            rx: session_tx().subscribe(),
        }
    }

    /// Returns `true` if the session has not changed since capture.
    #[must_use]
    pub fn is_current(&self) -> bool {
        *self.rx.borrow() == self.epoch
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

    /// Resolves when the epoch changes (session invalidated).
    pub async fn cancelled(&mut self) {
        while self.is_current() {
            if self.rx.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Spawn a task that auto-cancels on session change.
///
/// `build` receives a [`SessionGuard`] it can use for fine-grained checks.
/// The entire future is dropped when the epoch advances.
pub fn spawn_session_scoped<F, Fut>(build: F)
where
    F: FnOnce(SessionGuard) -> Fut + 'static,
    Fut: std::future::Future<Output = ()> + 'static,
{
    let guard = SessionGuard::capture();
    let mut cancel = guard.clone();
    crate::helpers::spawn(async move {
        tokio::select! {
            () = cancel.cancelled() => {}
            () = build(guard) => {}
        }
    });
}
