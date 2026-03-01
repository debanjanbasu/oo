//! Adaptive timing engine for efficient background operations.
//!
//! Provides smart scheduling based on actual needs rather than fixed intervals.

use crate::helpers::async_utils::sleep_ms;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering as AtomicOrdering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock};

/// Unique identifier for timing events
static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimingEventId(u64);

impl TimingEventId {
    pub fn new() -> Self {
        Self(NEXT_EVENT_ID.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

/// Adaptive timer that calculates optimal sleep durations
pub struct AdaptiveTimer {
    events: Arc<RwLock<HashMap<TimingEventId, Instant>>>,
    default_interval: Duration,
}

impl AdaptiveTimer {
    pub fn new(default_interval: Duration) -> Self {
        Self {
            events: Arc::new(RwLock::new(HashMap::new())),
            default_interval,
        }
    }

    /// Register an event that needs to happen at a specific time
    pub async fn register_event(&self, when: Instant) -> TimingEventId {
        let id = TimingEventId::new();
        self.events.write().await.insert(id, when);
        id
    }

    /// Update the time for an existing event
    pub async fn update_event(&self, id: TimingEventId, when: Instant) -> bool {
        self.events.write().await.insert(id, when).is_some()
    }

    /// Remove an event
    pub async fn remove_event(&self, id: TimingEventId) -> bool {
        self.events.write().await.remove(&id).is_some()
    }

    /// Calculate the optimal sleep duration based on all registered events
    pub async fn calculate_sleep_duration(&self) -> Duration {
        let now = Instant::now();
        let events = self.events.read().await;
        
        if events.is_empty() {
            return self.default_interval;
        }

        let mut min_duration = self.default_interval;
        let mut has_future_events = false;

        for &event_time in events.values() {
            if event_time > now {
                has_future_events = true;
                let duration = event_time.duration_since(now);
                if duration < min_duration {
                    min_duration = duration;
                }
            }
        }

        // If all events are in the past, wake up soon to handle them
        if !has_future_events {
            Duration::from_millis(100)
        } else {
            // Cap the sleep duration to prevent excessively long sleeps
            min_duration.min(self.default_interval)
        }
    }

    /// Sleep until the next event or default interval, whichever comes first
    pub async fn sleep_until_needed(&self) {
        let duration = self.calculate_sleep_duration().await;
        // Convert to milliseconds, but ensure at least 10ms to prevent busy looping
        let ms = duration.as_millis().max(10) as u64;
        sleep_ms(ms).await;
    }

    /// Get the number of registered events
    pub async fn event_count(&self) -> usize {
        self.events.read().await.len()
    }
}

impl Default for AdaptiveTimer {
    fn default() -> Self {
        Self::new(Duration::from_secs(30))
    }
}

/// Timing coordinator that manages multiple adaptive timers
pub struct TimingCoordinator {
    timers: Arc<RwLock<HashMap<String, Arc<AdaptiveTimer>>>>,
}

impl TimingCoordinator {
    pub fn new() -> Self {
        Self {
            timers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Get or create a timer with a specific name
    pub async fn get_timer(&self, name: &str, default_interval: Duration) -> Arc<AdaptiveTimer> {
        let timers = self.timers.read().await;
        if let Some(timer) = timers.get(name) {
            return timer.clone();
        }
        drop(timers);

        let mut timers = self.timers.write().await;
        if let Some(timer) = timers.get(name) {
            return timer.clone();
        }

        let timer = Arc::new(AdaptiveTimer::new(default_interval));
        timers.insert(name.to_string(), timer.clone());
        timer
    }

    /// Remove a timer
    pub async fn remove_timer(&self, name: &str) -> bool {
        self.timers.write().await.remove(name).is_some()
    }
}

// Static instance of the timing coordinator
static TIMING_COORDINATOR: tokio::sync::OnceCell<Arc<TimingCoordinator>> = tokio::sync::OnceCell::const_new();

/// Get the global timing coordinator instance
pub async fn get_timing_coordinator() -> Arc<TimingCoordinator> {
    TIMING_COORDINATOR
        .get_or_init(|| async { Arc::new(TimingCoordinator::new()) })
        .await
        .clone()
}

/// Helper function to get a named timer
pub async fn get_timer(name: &str, default_interval: Duration) -> Arc<AdaptiveTimer> {
    get_timing_coordinator().await.get_timer(name, default_interval).await
}