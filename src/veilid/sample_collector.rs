//! Sample collection for dictionary training.
//!
//! Collects patterns from user data using an LRU cache to limit memory usage.
//! Patterns are periodically flushed to the training queue for persistence.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use anyhow::Result;

use super::pattern_extractor::ChatPattern;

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

/// Sample collector with LRU cache for chat patterns.
pub struct SampleCollector {
    chat_cache: LruCache<PatternHash, ChatPattern>,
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
}

/// Simple LRU cache implementation.
struct LruCache<K, V> {
    entries: HashMap<K, V>,
    order: Vec<K>,
    capacity: NonZeroUsize,
}

impl<K: Clone + Eq + std::hash::Hash, V> LruCache<K, V> {
    fn new(capacity: NonZeroUsize) -> Self {
        Self {
            entries: HashMap::new(),
            order: Vec::new(),
            capacity,
        }
    }

    fn push(&mut self, key: K, value: V) {
        if self.entries.len() >= self.capacity.get() {
            if let Some(old_key) = self.order.first().cloned() {
                self.entries.remove(&old_key);
                self.order.remove(0);
            }
        }
        if !self.entries.contains_key(&key) {
            self.order.push(key.clone());
        }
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
        }
    }

    fn collect_chat(&mut self, pattern: ChatPattern) {
        let hash = PatternHash::from_chat(&pattern);
        self.chat_cache.push(hash, pattern);
        PENDING_COUNT.fetch_add(1, Ordering::Relaxed);
    }

    fn drain_chat(&self) -> Vec<ChatPattern> {
        self.chat_cache.iter().cloned().collect()
    }

    fn clear(&mut self) {
        self.chat_cache.clear();
        PENDING_COUNT.store(0, Ordering::Relaxed);
    }

    #[allow(clippy::unused_self)]
    fn pending_count(&self) -> usize {
        PENDING_COUNT.load(Ordering::Relaxed)
    }
}

/// Acquire the global collector lock, returning an error on poison.
fn lock_collector() -> Result<std::sync::MutexGuard<'static, Option<SampleCollector>>> {
    COLLECTOR
        .lock()
        .map_err(|_| anyhow::anyhow!("sample collector lock poisoned"))
}

/// Initialize the global sample collector.
pub fn init() -> Result<()> {
    lock_collector()?.replace(SampleCollector::new());
    Ok(())
}

/// Collect a chat pattern.
pub fn collect_chat(pattern: ChatPattern) -> Result<()> {
    let mut guard = lock_collector()?;
    if let Some(collector) = guard.as_mut() {
        collector.collect_chat(pattern);

        if collector.pending_count() >= FLUSH_THRESHOLD {
            drop(guard);
            if let Err(e) = flush() {
                dioxus::logger::tracing::warn!("failed to flush samples: {:?}", e);
            }
        }
    }
    Ok(())
}

/// Flush all collected samples to the training queue.
pub fn flush() -> Result<()> {
    let (chat, structured) = {
        let mut guard = lock_collector()?;
        if let Some(collector) = guard.as_mut() {
            let chat = collector.drain_chat();
            collector.clear();
            (chat, Vec::new())
        } else {
            return Ok(());
        }
    };

    super::training_queue::persist_samples(&chat, &structured)
}
