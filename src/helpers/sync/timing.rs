//! Adaptive timing engine for efficient background operations.
//!
//! Provides smart scheduling based on actual needs rather than fixed intervals.
//! Uses `Instant` on native (monotonic, no clock-skew) and epoch-millis on WASM.

use crate::helpers::async_utils::sleep_ms;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering as AtomicOrdering},
        Arc,
    },
};
use tokio::sync::RwLock;

// ---------------------------------------------------------------------------
// Cross-platform Timestamp
// ---------------------------------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
type Timestamp = std::time::Instant;

#[cfg(target_arch = "wasm32")]
type Timestamp = u64; // epoch millis

fn now() -> Timestamp {
    #[cfg(not(target_arch = "wasm32"))]
    { std::time::Instant::now() }
    #[cfg(target_arch = "wasm32")]
    { crate::helpers::async_utils::now_epoch_millis() }
}

/// Compute a timestamp `ms` milliseconds from now.
fn from_now(ms: u64) -> Timestamp {
    #[cfg(not(target_arch = "wasm32"))]
    { std::time::Instant::now() + std::time::Duration::from_millis(ms) }
    #[cfg(target_arch = "wasm32")]
    { crate::helpers::async_utils::now_epoch_millis() + ms }
}

/// Milliseconds remaining until `target`, clamped to 0 if in the past.
#[allow(clippy::cast_possible_truncation)]
fn ms_until(target: Timestamp) -> u64 {
    let n = now();
    #[cfg(not(target_arch = "wasm32"))]
    { target.saturating_duration_since(n).as_millis() as u64 }
    #[cfg(target_arch = "wasm32")]
    { target.saturating_sub(n) }
}

// ---------------------------------------------------------------------------
// Adaptive Timer
// ---------------------------------------------------------------------------

static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimingEventId(u64);

impl TimingEventId {
    pub fn new() -> Self {
        Self(NEXT_EVENT_ID.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

type TimingHeap = BinaryHeap<Reverse<(Timestamp, TimingEventId)>>;

/// Adaptive timer with O(1) next-event lookup via `BinaryHeap`.
pub struct AdaptiveTimer {
    events: Arc<RwLock<HashMap<TimingEventId, Timestamp>>>,
    heap: Arc<RwLock<TimingHeap>>,
    default_interval_ms: u64,
}

impl AdaptiveTimer {
    pub fn new(default_interval_ms: u64) -> Self {
        Self {
            events: Arc::new(RwLock::new(HashMap::new())),
            heap: Arc::new(RwLock::new(BinaryHeap::new())),
            default_interval_ms,
        }
    }

    /// Register an event `ms_from_now` milliseconds in the future.
    pub async fn register_event(&self, ms_from_now: u64) -> TimingEventId {
        let id = TimingEventId::new();
        let when = from_now(ms_from_now);
        self.events.write().await.insert(id, when);
        self.heap.write().await.push(Reverse((when, id)));
        id
    }

    /// Update the time for an existing event.
    pub async fn update_event(&self, id: TimingEventId, ms_from_now: u64) -> bool {
        let when = from_now(ms_from_now);
        let existed = self.events.write().await.insert(id, when).is_some();
        self.heap.write().await.push(Reverse((when, id)));
        existed
    }

    /// Remove an event.
    pub async fn remove_event(&self, id: TimingEventId) -> bool {
        self.events.write().await.remove(&id).is_some()
    }

    /// Calculate the optimal sleep duration (ms) based on all registered events.
    pub async fn calculate_sleep_ms(&self) -> u64 {
        let events = self.events.read().await;

        if events.is_empty() {
            return self.default_interval_ms;
        }

        let mut heap = self.heap.write().await;
        // Drain stale entries from the top
        while let Some(&Reverse((time, id))) = heap.peek() {
            match events.get(&id) {
                Some(&registered) if registered == time => break,
                _ => {
                    heap.pop();
                }
            }
        }

        match heap.peek() {
            Some(&Reverse((time, _))) => {
                let remaining = ms_until(time);
                if remaining == 0 { 100 } else { remaining.min(self.default_interval_ms) }
            }
            None => self.default_interval_ms,
        }
    }

    /// Sleep until the next event or default interval, whichever comes first.
    pub async fn sleep_until_needed(&self) {
        let ms = self.calculate_sleep_ms().await.max(10);
        sleep_ms(ms).await;
    }

    /// Get the number of registered events.
    pub async fn event_count(&self) -> usize {
        self.events.read().await.len()
    }
}

impl Default for AdaptiveTimer {
    fn default() -> Self {
        Self::new(30_000)
    }
}

/// Timing coordinator that manages multiple adaptive timers.
pub struct TimingCoordinator {
    timers: Arc<RwLock<HashMap<String, Arc<AdaptiveTimer>>>>,
}

impl TimingCoordinator {
    pub fn new() -> Self {
        Self {
            timers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Get or create a timer with a specific name.
    pub async fn get_timer(&self, name: &str, default_interval_ms: u64) -> Arc<AdaptiveTimer> {
        let timers = self.timers.read().await;
        if let Some(timer) = timers.get(name) {
            return timer.clone();
        }
        drop(timers);

        let mut timers = self.timers.write().await;
        if let Some(timer) = timers.get(name) {
            return timer.clone();
        }

        let timer = Arc::new(AdaptiveTimer::new(default_interval_ms));
        timers.insert(name.to_string(), timer.clone());
        timer
    }

    /// Remove a timer.
    pub async fn remove_timer(&self, name: &str) -> bool {
        self.timers.write().await.remove(name).is_some()
    }
}

static TIMING_COORDINATOR: tokio::sync::OnceCell<Arc<TimingCoordinator>> = tokio::sync::OnceCell::const_new();

/// Get the global timing coordinator instance.
pub async fn get_timing_coordinator() -> Arc<TimingCoordinator> {
    TIMING_COORDINATOR
        .get_or_init(|| async { Arc::new(TimingCoordinator::new()) })
        .await
        .clone()
}

/// Helper function to get a named timer (interval in milliseconds).
pub async fn get_timer(name: &str, default_interval_ms: u64) -> Arc<AdaptiveTimer> {
    get_timing_coordinator().await.get_timer(name, default_interval_ms).await
}
