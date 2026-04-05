//! Sample collection for dictionary training.
//!
//! Collects chat and structured patterns from user data using an LRU cache
//! to limit memory usage. Patterns are periodically flushed to the training
//! queue for persistence. When patterns are persisted, the trainer is notified
//! via [`dict_trainer::TRAIN_NOTIFY`] to wake reactively.

use std::{
    collections::{hash_map::DefaultHasher, VecDeque},
    hash::{Hash, Hasher},
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, MutexGuard,
    },
};

use anyhow::Result;
use std::collections::HashMap;
use crate::helpers::spawn;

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
    chat_cache: LruCache<PatternHash, ChatPattern>,
    structured_cache: LruCache<PatternHash, StructuredPattern>,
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

    fn push(&mut self, key: K, value: V) {
        if self.entries.contains_key(&key) {
            // Existing key: move to back (most recently used)
            // Search from back since recently used items are near the end
            if let Some(pos) = self.order.iter().rposition(|k2| k2 == &key) {
                self.order.remove(pos);
            }
        } else if self.entries.len() >= self.capacity.get() {
            // New key at capacity: evict oldest
            if let Some(old_key) = self.order.pop_front() {
                self.entries.remove(&old_key);
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    fn iter(&self) -> impl Iterator<Item = &V> {
        self.entries.values()
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }
}

impl SampleCollector {
    fn new() -> Self {
        Self {
            chat_cache: LruCache::new(LRU_CAPACITY),
            structured_cache: LruCache::new(LRU_CAPACITY),
        }
    }

    fn collect_chat(&mut self, pattern: ChatPattern) {
        let hash = PatternHash::from_chat(&pattern);
        self.chat_cache.push(hash, pattern);
        PENDING_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    fn collect_structured(&mut self, pattern: StructuredPattern) {
        let hash = PatternHash::from_structured(&pattern);
        self.structured_cache.push(hash, pattern);
        PENDING_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot_chat(&self) -> Vec<ChatPattern> {
        self.chat_cache.iter().cloned().collect()
    }

    fn snapshot_structured(&self) -> Vec<StructuredPattern> {
        self.structured_cache.iter().cloned().collect()
    }

    fn clear(&mut self) {
        self.chat_cache.clear();
        self.structured_cache.clear();
        PENDING_COUNT.store(0, Ordering::Relaxed);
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
                let _ = flush().await;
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
    if let Err(e) = collect_structured(
        crate::compression::patterns::extract_structured_pattern(keys),
    ) {
        dioxus::logger::tracing::warn!("Structured sample collection failed: {e}");
    }
}

/// Flush all collected samples to the training queue and notify the trainer.
pub async fn flush() -> Result<()> {
    let (chat, structured) = {
        let mut guard = lock_collector()?;
        if let Some(collector) = guard.as_mut() {
            let chat = collector.snapshot_chat();
            let structured = collector.snapshot_structured();
            collector.clear();
            (chat, structured)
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
