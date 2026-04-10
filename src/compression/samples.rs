//! Sample collection for dictionary training.
//!
//! Collects chat and structured patterns from user data using an LRU cache
//! to limit memory usage. Patterns are periodically flushed to the training
//! queue for persistence. When patterns are persisted, the trainer is notified
//! via [`dict_trainer::TRAIN_NOTIFY`] to wake reactively.

use std::{
    collections::{VecDeque, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    num::NonZeroUsize,
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
};

use crate::helpers::{spawn, sync::background_errors::report_nonfatal};
use anyhow::Result;
use std::collections::HashMap;

use super::patterns::{ChatPattern, StructuredPattern};

/// Maximum entries in each LRU cache.
const LRU_CAPACITY: NonZeroUsize = match NonZeroUsize::new(10_000) {
    Some(v) => v,
    None => unreachable!(),
};

/// Threshold of pending samples before automatic flush.
const FLUSH_THRESHOLD: usize = 100;

/// Global sample collector instance.
static COLLECTOR: Mutex<Option<SampleCollector>> = Mutex::new(None);

/// Pending sample count for automatic flush trigger.
static PENDING_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Sample collector with LRU cache for chat and structured patterns.
pub struct SampleCollector {
    caches: PatternCaches,
}

/// Hash wrapper for pattern deduplication.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PatternHash(u64);

impl PatternHash {
    fn from_chat(pattern: &ChatPattern) -> Self {
        let mut hasher = DefaultHasher::new();
        let mut words: Vec<_> = pattern.word_freq.keys().collect();
        words.sort();
        for w in words {
            w.hash(&mut hasher);
        }
        Self(hasher.finish())
    }

    fn from_structured(pattern: &StructuredPattern) -> Self {
        let mut hasher = DefaultHasher::new();
        pattern.template.hash(&mut hasher);
        let mut keys: Vec<&String> = pattern.keys.iter().collect();
        keys.sort();
        for k in keys {
            k.hash(&mut hasher);
        }
        Self(hasher.finish())
    }
}

/// Simple hand-rolled LRU cache for zero-dependency simplicity.
///
/// Limitations: O(n) eviction lookup via `VecDeque` scan on existing keys;
/// acceptable here because cache hits are rare relative to pushes, and the
/// capacity is bounded by `LRU_CAPACITY`.
struct LruCache<K, V> {
    entries: HashMap<K, V>,
    order: VecDeque<K>,
    capacity: NonZeroUsize,
}

impl<K: Clone + Eq + std::hash::Hash, V> LruCache<K, V> {
    fn new(capacity: NonZeroUsize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn upsert(&mut self, key: K, value: V) {
        if self.move_existing_to_mru(&key) {
            self.order.push_back(key.clone());
            self.entries.insert(key, value);
            return;
        }

        self.evict_oldest_if_full();
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    fn move_existing_to_mru(&mut self, key: &K) -> bool {
        // Fast miss path: avoid scanning `order` unless the key exists.
        if !self.entries.contains_key(key) {
            return false;
        }

        // Existing-key refresh is bounded by LRU capacity.
        if let Some(pos) = self.order.iter().position(|k2| k2 == key) {
            self.order.remove(pos);
            return true;
        }
        debug_assert!(
            false,
            "LRU order/index out of sync: key existed in entries but not in order"
        );
        false
    }

    fn evict_oldest_if_full(&mut self) {
        if self.entries.len() < self.capacity.get() {
            return;
        }
        if let Some(old_key) = self.order.pop_front() {
            self.entries.remove(&old_key);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    fn drain_values(&mut self) -> Vec<V> {
        self.order.clear();
        self.entries.drain().map(|(_, v)| v).collect()
    }
}

/// Internal boundary for all pattern-cache interactions.
struct PatternCaches {
    chat: LruCache<PatternHash, ChatPattern>,
    structured: LruCache<PatternHash, StructuredPattern>,
}

impl PatternCaches {
    fn new() -> Self {
        Self {
            chat: LruCache::new(LRU_CAPACITY),
            structured: LruCache::new(LRU_CAPACITY),
        }
    }

    fn insert_chat(&mut self, pattern: ChatPattern) {
        self.chat.upsert(PatternHash::from_chat(&pattern), pattern);
    }

    fn insert_structured(&mut self, pattern: StructuredPattern) {
        self.structured
            .upsert(PatternHash::from_structured(&pattern), pattern);
    }

    fn clear(&mut self) {
        self.chat.clear();
        self.structured.clear();
    }

    fn drain(&mut self) -> (Vec<ChatPattern>, Vec<StructuredPattern>) {
        (self.chat.drain_values(), self.structured.drain_values())
    }
}

impl SampleCollector {
    fn new() -> Self {
        Self {
            caches: PatternCaches::new(),
        }
    }

    fn collect_chat(&mut self, pattern: ChatPattern) {
        self.caches.insert_chat(pattern);
        PENDING_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    fn collect_structured(&mut self, pattern: StructuredPattern) {
        self.caches.insert_structured(pattern);
        PENDING_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    fn clear(&mut self) {
        self.caches.clear();
        PENDING_COUNT.store(0, Ordering::Relaxed);
    }

    fn drain_samples(&mut self) -> (Vec<ChatPattern>, Vec<StructuredPattern>) {
        let drained = self.caches.drain();
        PENDING_COUNT.store(0, Ordering::Relaxed);
        drained
    }
}

/// Returns the number of pending samples in the collector.
fn pending_count() -> usize {
    PENDING_COUNT.load(Ordering::Relaxed)
}

/// Acquire the global collector lock, returning an error on poison.
fn lock_collector() -> Result<MutexGuard<'static, Option<SampleCollector>>> {
    COLLECTOR
        .lock()
        .map_err(|_| anyhow::anyhow!("sample collector lock poisoned"))
}

/// Initialize the global sample collector.
pub fn init() -> Result<()> {
    lock_collector()?.replace(SampleCollector::new());
    Ok(())
}

/// Apply a function to the collector and auto-flush at threshold.
fn with_collector(f: impl FnOnce(&mut SampleCollector)) -> Result<()> {
    let mut guard = lock_collector()?;
    if let Some(collector) = guard.as_mut() {
        f(collector);
        if pending_count() >= FLUSH_THRESHOLD {
            drop(guard);
            spawn(async {
                if let Err(e) = flush().await {
                    report_nonfatal("compression.samples", "Auto-flush failed", e);
                }
            });
        }
    }
    Ok(())
}

/// Collect a chat pattern. Triggers auto-flush at threshold.
pub fn collect_chat(pattern: ChatPattern) -> Result<()> {
    with_collector(|c| c.collect_chat(pattern))
}

/// Collect a structured pattern. Triggers auto-flush at threshold.
pub fn collect_structured(pattern: StructuredPattern) -> Result<()> {
    with_collector(|c| c.collect_structured(pattern))
}

/// Convenience: extract a structured pattern from field names and collect it.
/// Logs and swallows errors — this is a non-critical training side-effect.
pub fn collect_fields(keys: &[&str]) {
    if let Err(e) = collect_structured(crate::compression::patterns::extract_structured_pattern(
        keys,
    )) {
        report_nonfatal(
            "compression.samples",
            "Structured sample collection failed",
            e,
        );
    }
}

/// Flush all collected samples to the training queue and notify the trainer.
pub async fn flush() -> Result<()> {
    let (chat, structured) = {
        let mut guard = lock_collector()?;
        if let Some(collector) = guard.as_mut() {
            collector.drain_samples()
        } else {
            return Ok(());
        }
    };

    if chat.is_empty() && structured.is_empty() {
        return Ok(());
    }

    super::training_queue::persist_samples(&chat, &structured).await?;

    // Notify trainer that new samples are available
    super::trainer::TRAIN_NOTIFY.notify_one();

    Ok(())
}

/// Clears the global sample collector (e.g. on logout).
pub fn clear_collector() {
    if let Ok(mut guard) = lock_collector()
        && let Some(collector) = guard.as_mut()
    {
        collector.clear();
    }
}
