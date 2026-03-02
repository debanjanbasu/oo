//! Adaptive timing engine for efficient background operations.
//!
//! Provides smart scheduling based on actual needs rather than fixed intervals.
//! Uses epoch milliseconds instead of `std::time::Instant` for WASM compatibility.

use crate::helpers::async_utils::{now_epoch_millis, sleep_ms};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering as AtomicOrdering},
        Arc,
    },
};
use tokio::sync::RwLock;

/// Unique identifier for timing events
static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimingEventId(u64);

impl TimingEventId {
    pub fn new() -> Self {
        Self(NEXT_EVENT_ID.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

/// Epoch-millis min-heap: smallest timestamp at the top.
type TimingHeap = BinaryHeap<Reverse<(u64, TimingEventId)>>;

/// Adaptive timer that calculates optimal sleep durations.
/// Uses a `BinaryHeap` for O(1) next-event lookup instead of O(n) scan.
pub struct AdaptiveTimer {
    events: Arc<RwLock<HashMap<TimingEventId, u64>>>,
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

    /// Register an event that needs to happen at a specific epoch-millis time.
    pub async fn register_event(&self, when_ms: u64) -> TimingEventId {
        let id = TimingEventId::new();
        self.events.write().await.insert(id, when_ms);
        self.heap.write().await.push(Reverse((when_ms, id)));
        id
    }

    /// Update the time for an existing event.
    pub async fn update_event(&self, id: TimingEventId, when_ms: u64) -> bool {
        let existed = self.events.write().await.insert(id, when_ms).is_some();
        self.heap.write().await.push(Reverse((when_ms, id)));
        existed
    }

    /// Remove an event.
    pub async fn remove_event(&self, id: TimingEventId) -> bool {
        self.events.write().await.remove(&id).is_some()
    }

    /// Calculate the optimal sleep duration (ms) based on all registered events.
    pub async fn calculate_sleep_ms(&self) -> u64 {
        let now = now_epoch_millis();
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
            Some(&Reverse((time, _))) if time > now => {
                (time - now).min(self.default_interval_ms)
            }
            Some(_) => 100, // event in the past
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

// Static instance of the timing coordinator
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