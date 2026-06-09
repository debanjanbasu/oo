use std::{
    collections::{HashMap, VecDeque},
    hash::Hash,
    mem,
};

pub struct CoalescedEntry<T> {
    pending: Option<T>,
    queued: bool,
    in_flight: bool,
    force_resync: bool,
}

impl<T> Default for CoalescedEntry<T> {
    fn default() -> Self {
        Self {
            pending: None,
            queued: false,
            in_flight: false,
            force_resync: false,
        }
    }
}

pub struct CoalescedState<K, T> {
    queue: VecDeque<K>,
    entries: HashMap<K, CoalescedEntry<T>>,
    overflow_resync_queued: bool,
    overflow_resync_in_flight: bool,
}

impl<K, T> Default for CoalescedState<K, T> {
    fn default() -> Self {
        Self {
            queue: VecDeque::new(),
            entries: HashMap::new(),
            overflow_resync_queued: false,
            overflow_resync_in_flight: false,
        }
    }
}

pub enum CoalescedJob<K, T> {
    Item(K, T, bool),
    OverflowResync,
}

pub struct EnqueueResult {
    pub notify: bool,
    pub overflow_started: bool,
    /// `true` when the key already existed in the entries map before this
    /// enqueue (in-flight or had pending state). Callers use this to decide
    /// whether to debounce the dispatch notification.
    pub had_prior_entry: bool,
}

impl<K, T> CoalescedState<K, T>
where
    K: Clone + Eq + Hash,
{
    pub fn enqueue(
        &mut self,
        key: K,
        value: T,
        force_resync: bool,
        capacity: Option<usize>,
        merge_pending: impl FnOnce(&mut T, &T),
    ) -> EnqueueResult {
        let mut notify = false;
        let mut overflow_started = false;

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.force_resync |= force_resync;
            if let Some(pending) = entry.pending.as_mut() {
                merge_pending(pending, &value);
            } else {
                entry.pending = Some(value);
            }
            if !entry.queued && !entry.in_flight {
                entry.queued = true;
                self.queue.push_back(key);
                notify = true;
            }
            return EnqueueResult {
                notify,
                overflow_started,
                had_prior_entry: true,
            };
        }

        if capacity.is_none_or(|cap| self.entries.len() < cap) {
            self.entries.insert(
                key.clone(),
                CoalescedEntry {
                    pending: Some(value),
                    queued: true,
                    in_flight: false,
                    force_resync,
                },
            );
            self.queue.push_back(key);
            return EnqueueResult {
                notify: true,
                overflow_started,
                had_prior_entry: false,
            };
        }

        if self.overflow_resync_in_flight {
            self.overflow_resync_queued = true;
        } else if !self.overflow_resync_queued {
            self.overflow_resync_queued = true;
            notify = true;
            overflow_started = true;
        }

        EnqueueResult {
            notify,
            overflow_started,
            had_prior_entry: false,
        }
    }

    pub fn take_next(&mut self) -> Option<CoalescedJob<K, T>> {
        if self.overflow_resync_queued {
            self.overflow_resync_queued = false;
            self.overflow_resync_in_flight = true;
            return Some(CoalescedJob::OverflowResync);
        }

        while let Some(key) = self.queue.pop_front() {
            let mut remove = false;
            let mut job = None;
            {
                let Some(entry) = self.entries.get_mut(&key) else {
                    continue;
                };
                entry.queued = false;
                if let Some(change) = entry.pending.take() {
                    entry.in_flight = true;
                    job = Some(CoalescedJob::Item(
                        key.clone(),
                        change,
                        mem::take(&mut entry.force_resync),
                    ));
                } else if !entry.in_flight {
                    remove = true;
                }
            }
            if remove {
                self.entries.remove(&key);
            }
            if let Some(job) = job {
                return Some(job);
            }
        }

        None
    }

    pub fn finish_item(&mut self, key: &K) -> bool {
        let mut requeue = false;
        let mut remove = false;
        {
            let Some(entry) = self.entries.get_mut(key) else {
                return false;
            };
            entry.in_flight = false;
            if entry.pending.is_some() {
                if !entry.queued {
                    entry.queued = true;
                    requeue = true;
                }
            } else if !entry.queued {
                remove = true;
            }
        }
        if requeue {
            self.queue.push_back(key.clone());
        }
        if remove {
            self.entries.remove(key);
        }
        requeue
    }

    pub const fn finish_overflow(&mut self) -> bool {
        self.overflow_resync_in_flight = false;
        self.overflow_resync_queued
    }
}
