//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight
//! - collapsing overflow into a bounded forced-resync sweep instead of
//!   dropping changes when the dirty-key set is saturated

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

use tokio::sync::{Notify, Semaphore};
use veilid_core::{RecordKey, VeilidValueChange};

use crate::{
    chat::{
        conversation::ConversationIndex,
        local_store,
        manager::{is_watched_conversation, renew_watch, should_renew},
        record, watcher,
    },
    config,
    helpers::spawn,
    session::epoch as session,
    storage::{background_errors::report_nonfatal, store_trait::load_local},
    user::{ctx::UserCtx, watcher as user_watcher},
    veilid::coalesced_queue::{CoalescedJob, CoalescedState},
};

static CHANGE_DISPATCHER: OnceLock<Arc<DirtyChangeDispatcher>> = OnceLock::new();

struct DirtyChangeDispatcher {
    state: Mutex<CoalescedState<Arc<str>, VeilidValueChange>>,
    /// Avoids re-formatting the same `RecordKey` on every incoming event.
    /// Bounded by active watched records (typically single-digit count).
    key_cache: Mutex<HashMap<RecordKey, Arc<str>>>,
    notify: Notify,
}

enum DispatchJob {
    Key(Arc<str>, Box<VeilidValueChange>, bool),
    OverflowResync,
}

impl DirtyChangeDispatcher {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(CoalescedState::default()),
            key_cache: Mutex::new(HashMap::new()),
            notify: Notify::new(),
        })
    }

    fn enqueue(&self, change: VeilidValueChange) {
        let key: Arc<str> = {
            let mut cache = self.key_cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = cache.get(&change.key) {
                cached.clone()
            } else {
                let formatted = Arc::from(change.key.to_string());
                cache.insert(change.key.clone(), Arc::clone(&formatted));
                formatted
            }
        };
        let force_resync = needs_forced_resync(&change);
        let result = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.enqueue(
                key,
                change,
                force_resync,
                Some(config::dispatcher::CHANNEL_CAPACITY),
                merge_pending_change,
            )
        };

        if result.overflow_started {
            report_nonfatal(
                "veilid.change_dispatcher",
                "Dirty-key capacity exceeded; scheduling forced conversation resync",
                format!("capacity={}", config::dispatcher::CHANNEL_CAPACITY),
            );
        }
        if result.notify {
            self.notify.notify_one();
        }
    }

    fn take_next(&self) -> Option<DispatchJob> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.take_next()? {
            CoalescedJob::Item(key, change, force_resync) => {
                Some(DispatchJob::Key(key, Box::new(change), force_resync))
            }
            CoalescedJob::OverflowResync => Some(DispatchJob::OverflowResync),
        }
    }

    fn notify_if(&self, f: impl FnOnce(&mut CoalescedState<Arc<str>, VeilidValueChange>) -> bool) {
        let should_notify = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            f(&mut guard)
        };
        if should_notify {
            self.notify.notify_one();
        }
    }

    fn finish_key(&self, key: &Arc<str>) {
        self.notify_if(|state| state.finish_item(key));
    }

    fn finish_overflow(&self) {
        self.notify_if(super::coalesced_queue::CoalescedState::finish_overflow);
    }

    async fn wait_for_work(&self) {
        self.notify.notified().await;
    }
}

pub fn needs_forced_resync(change: &VeilidValueChange) -> bool {
    change.count == 0 || change.subkeys.is_empty()
}

pub fn merge_pending_change(existing: &mut VeilidValueChange, change: &VeilidValueChange) {
    existing.subkeys = existing.subkeys.union(&change.subkeys);
    existing.count = existing.count.min(change.count);
    existing.value = None;
}

async fn handle_change(key: Arc<str>, change: VeilidValueChange, force_resync: bool) {
    let guard = session::SessionGuard::capture();

    if let Some(ctx) = UserCtx::try_current() {
        match local_store::load_for_account(&ctx.account_id, &key).await {
            Ok(conv) if conv.has_conv_key() => {
                if !guard.is_current() {
                    return;
                }
                if change.count == 0 && is_watched_conversation(&key) && should_renew(&key) {
                    let renew_key = Arc::clone(&key);
                    spawn(async move {
                        renew_watch(&renew_key).await;
                    });
                }
                let subkeys = if force_resync {
                    record::full_conversation_subkeys(conv.roster.members.len())
                } else {
                    change.subkeys.clone()
                };
                watcher::handle_conversation_change(
                    Arc::clone(&key),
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
                    Arc::from(key.as_str()),
                    record::full_conversation_subkeys(conv.roster.members.len()),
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
                        handle_change(Arc::clone(&key), *change, force_resync).await;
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
