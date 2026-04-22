//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight
//! - collapsing overflow into a bounded forced-resync sweep instead of
//!   dropping changes when the dirty-key set is saturated

use std::{
    collections::{HashMap, VecDeque},
    mem,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use tokio::sync::{Notify, Semaphore};
use veilid_core::{ValueSubkeyRangeSet, VeilidValueChange};

use crate::{
    chat::{
        conversation::ConversationIndex,
        local_store,
        manager::{is_watched_conversation, renew_watch},
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest},
        record, watcher,
    },
    config,
    helpers::spawn,
    session::epoch as session,
    storage::{background_errors::report_nonfatal, store_trait::load_local},
    user::{ctx::UserCtx, watcher as user_watcher},
};

static CHANGE_DISPATCHER: OnceLock<Arc<DirtyChangeDispatcher>> = OnceLock::new();

#[derive(Default)]
struct DirtyChangeState {
    queue: VecDeque<Arc<str>>,
    entries: HashMap<Arc<str>, DirtyChangeEntry>,
    overflow_resync_queued: bool,
    overflow_resync_in_flight: bool,
}

#[derive(Default)]
struct DirtyChangeEntry {
    pending: Option<VeilidValueChange>,
    queued: bool,
    in_flight: bool,
    force_resync: bool,
}

struct DirtyChangeDispatcher {
    state: Mutex<DirtyChangeState>,
    notify: Notify,
}

enum DispatchJob {
    Key(Arc<str>, Box<VeilidValueChange>, bool),
    OverflowResync,
}

impl DirtyChangeDispatcher {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(DirtyChangeState::default()),
            notify: Notify::new(),
        })
    }

    fn enqueue(&self, change: VeilidValueChange) {
        let key: Arc<str> = change.key.to_string().into();
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut should_notify = false;
        let mut overflow_started = false;

        if let Some(entry) = guard.entries.get_mut(&key) {
            entry.force_resync |= needs_forced_resync(&change);
            merge_pending_change(&mut entry.pending, change);
            if !entry.queued && !entry.in_flight {
                entry.queued = true;
                guard.queue.push_back(key);
                should_notify = true;
            }
        } else if guard.entries.len() < config::dispatcher::CHANNEL_CAPACITY {
            let mut entry = DirtyChangeEntry {
                force_resync: needs_forced_resync(&change),
                ..DirtyChangeEntry::default()
            };
            merge_pending_change(&mut entry.pending, change);
            entry.queued = true;
            guard.entries.insert(Arc::clone(&key), entry);
            guard.queue.push_back(key);
            should_notify = true;
        } else if guard.overflow_resync_in_flight {
            guard.overflow_resync_queued = true;
        } else if !guard.overflow_resync_queued {
            guard.overflow_resync_queued = true;
            should_notify = true;
            overflow_started = true;
        }

        drop(guard);

        if overflow_started {
            report_nonfatal(
                "veilid.change_dispatcher",
                "Dirty-key capacity exceeded; scheduling forced conversation resync",
                format!("capacity={}", config::dispatcher::CHANNEL_CAPACITY),
            );
        }
        if should_notify {
            self.notify.notify_one();
        }
    }

    fn take_next(&self) -> Option<DispatchJob> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);

        if guard.overflow_resync_queued {
            guard.overflow_resync_queued = false;
            guard.overflow_resync_in_flight = true;
            drop(guard);
            return Some(DispatchJob::OverflowResync);
        }

        while let Some(key) = guard.queue.pop_front() {
            let mut remove = false;
            let mut job = None;
            {
                let Some(entry) = guard.entries.get_mut(&key) else {
                    continue;
                };
                entry.queued = false;
                if let Some(change) = entry.pending.take() {
                    entry.in_flight = true;
                    job = Some(DispatchJob::Key(
                        Arc::clone(&key),
                        Box::new(change),
                        mem::take(&mut entry.force_resync),
                    ));
                } else if !entry.in_flight {
                    remove = true;
                }
            }
            if remove {
                guard.entries.remove(&key);
            }
            if let Some(job) = job {
                drop(guard);
                return Some(job);
            }
        }

        drop(guard);
        None
    }

    fn finish_key(&self, key: &Arc<str>) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut requeue = false;
        let mut remove = false;
        {
            let Some(entry) = guard.entries.get_mut(key) else {
                return;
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
            guard.queue.push_back(Arc::clone(key));
        }
        if remove {
            guard.entries.remove(key);
        }
        drop(guard);
        if requeue {
            self.notify.notify_one();
        }
    }

    fn finish_overflow(&self) {
        let should_notify = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.overflow_resync_in_flight = false;
            guard.overflow_resync_queued
        };
        if should_notify {
            self.notify.notify_one();
        }
    }

    async fn wait_for_work(&self) {
        self.notify.notified().await;
    }
}

fn needs_forced_resync(change: &VeilidValueChange) -> bool {
    change.count == 0 || change.subkeys.is_empty()
}

fn merge_pending_change(slot: &mut Option<VeilidValueChange>, change: VeilidValueChange) {
    if let Some(existing) = slot {
        existing.subkeys = existing.subkeys.union(&change.subkeys);
        existing.count = existing.count.min(change.count);
        existing.value = None;
        return;
    }
    *slot = Some(change);
}

fn full_conversation_subkeys(member_count: usize) -> ValueSubkeyRangeSet {
    let owner = ValueSubkeyRangeSet::single_range(
        ConversationManifest::SUBKEY,
        ConversationKeyRing::SUBKEY,
    );
    if member_count == 0 {
        return owner;
    }
    owner.union(&ValueSubkeyRangeSet::single_range(
        record::member_feed_subkey(0),
        record::member_page_subkey(member_count - 1),
    ))
}

async fn handle_change(change: VeilidValueChange, force_resync: bool) {
    let guard = session::SessionGuard::capture();
    let key: Arc<str> = change.key.to_string().into();

    if let Some(ctx) = UserCtx::try_current() {
        match local_store::load_for_account(&ctx.account_id, &key).await {
            Ok(conv) if conv.has_conv_key() => {
                if !guard.is_current() {
                    return;
                }
                if change.count == 0 && is_watched_conversation(&key) {
                    let renew_key = Arc::clone(&key);
                    spawn(async move {
                        renew_watch(&renew_key).await;
                    });
                }
                let subkeys = if force_resync {
                    full_conversation_subkeys(conv.roster.members.len())
                } else {
                    change.subkeys.clone()
                };
                watcher::handle_conversation_change(
                    key.to_string(),
                    subkeys,
                    session::current_epoch(),
                )
                .await;
                return;
            }
            Ok(_) => {}
            Err(e) => report_nonfatal(
                "veilid.change_dispatcher",
                "Failed to load local conversation while dispatching DHT change",
                format!("{key}: {e}"),
            ),
        }
    }

    if guard.is_current() {
        user_watcher::handle_dht_change(change).await;
    }
}

async fn resync_local_conversations() {
    let guard = session::SessionGuard::capture();
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };

    let index: ConversationIndex = match load_local(ctx.storage_key()).await {
        Ok(index) => index,
        Err(e) => {
            report_nonfatal(
                "veilid.change_dispatcher",
                "Failed to load ConversationIndex for forced resync",
                e,
            );
            return;
        }
    };

    for key in index.conversations.keys() {
        if !guard.is_current() {
            return;
        }
        match local_store::load_for_account(&ctx.account_id, key).await {
            Ok(conv) if conv.has_conv_key() => {
                watcher::handle_conversation_change(
                    key.clone(),
                    full_conversation_subkeys(conv.roster.members.len()),
                    session::current_epoch(),
                )
                .await;
            }
            Ok(_) => {}
            Err(e) => report_nonfatal(
                "veilid.change_dispatcher",
                "Failed to load conversation during forced resync",
                format!("{key}: {e}"),
            ),
        }
    }
}

pub fn init() {
    CHANGE_DISPATCHER.get_or_init(|| {
        let dispatcher = DirtyChangeDispatcher::new();
        spawn_supervisor(Arc::clone(&dispatcher));
        dispatcher
    });
}

fn spawn_supervisor(dispatcher: Arc<DirtyChangeDispatcher>) {
    let permits = Arc::new(Semaphore::new(config::dispatcher::MAX_CONCURRENT_HANDLERS));
    spawn(async move {
        loop {
            let Some(job) = dispatcher.take_next() else {
                dispatcher.wait_for_work().await;
                continue;
            };

            let permits = Arc::clone(&permits);
            let dispatcher = Arc::clone(&dispatcher);
            spawn(async move {
                let permit = match permits.acquire_owned().await {
                    Ok(permit) => permit,
                    Err(e) => {
                        report_nonfatal(
                            "veilid.change_dispatcher",
                            "Failed to acquire change-dispatch permit",
                            e,
                        );
                        match job {
                            DispatchJob::Key(key, _, _) => dispatcher.finish_key(&key),
                            DispatchJob::OverflowResync => dispatcher.finish_overflow(),
                        }
                        return;
                    }
                };

                match job {
                    DispatchJob::Key(key, change, force_resync) => {
                        handle_change(*change, force_resync).await;
                        dispatcher.finish_key(&key);
                    }
                    DispatchJob::OverflowResync => {
                        resync_local_conversations().await;
                        dispatcher.finish_overflow();
                    }
                }

                drop(permit);
            });
        }
    });
}

pub fn enqueue(change: VeilidValueChange) {
    let Some(dispatcher) = CHANGE_DISPATCHER.get() else {
        return;
    };
    dispatcher.enqueue(change);
}
