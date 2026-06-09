//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight
//! - collapsing overflow into a bounded forced-resync sweep instead of
//!   dropping changes when the dirty-key set is saturated

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock, PoisonError,
    },
};

use dioxus::logger::tracing::debug;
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
    helpers::{async_utils::sleep_ms, spawn},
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
    /// Set while a coalesce debounce timer is in-flight. Prevents spawning
    /// duplicate timers; cleared when the timer fires and calls `notify_one`.
    debounce_active: AtomicBool,
}

enum DispatchJob {
    Key(Arc<str>, Box<VeilidValueChange>, bool),
    OverflowResync,
}

/// Notification strategy returned by [`DirtyChangeDispatcher::enqueue`].
enum NotifyAction {
    /// No notification needed (key already queued or in-flight).
    None,
    /// Fresh key with no prior state — dispatch immediately.
    Immediate,
    /// Key had prior state — debounce before dispatching.
    Debounce,
}

impl DirtyChangeDispatcher {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(CoalescedState::default()),
            key_cache: Mutex::new(HashMap::new()),
            notify: Notify::new(),
            debounce_active: AtomicBool::new(false),
        })
    }

    fn enqueue(&self, change: VeilidValueChange) -> NotifyAction {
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

        if !result.notify {
            NotifyAction::None
        } else if result.had_prior_entry {
            NotifyAction::Debounce
        } else {
            NotifyAction::Immediate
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

    /// Returns `true` if the key has more pending work (caller should
    /// debounce-notify).
    fn finish_key(&self, key: &Arc<str>) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.finish_item(key)
    }

    /// Returns `true` if overflow is re-queued (caller should notify
    /// immediately — overflow is rare and should not be debounced).
    fn finish_overflow(&self) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.finish_overflow()
    }

    async fn wait_for_work(&self) {
        self.notify.notified().await;
    }
}

pub fn needs_forced_resync(change: &VeilidValueChange) -> bool {
    change.count == 0 || change.subkeys.is_empty()
}

/// Schedules a coalesced dispatch notification after
/// [`config::dispatcher::COALESCE_WINDOW_MS`].
///
/// At most one debounce timer runs at a time. If a timer is already active,
/// subsequent calls are no-ops — the pending events keep merging in the
/// [`CoalescedState`] and will be dispatched when the existing timer fires.
fn debounce_notify(dispatcher: &Arc<DirtyChangeDispatcher>) {
    if dispatcher
        .debounce_active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let d = Arc::clone(dispatcher);
        spawn(async move {
            sleep_ms(config::dispatcher::COALESCE_WINDOW_MS).await;
            d.debounce_active.store(false, Ordering::Release);
            d.notify.notify_one();
            debug!("coalesce debounce timer fired");
        });
    }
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
                            DispatchJob::Key(key, _, _) => {
                                if dispatcher.finish_key(&key) {
                                    debounce_notify(&dispatcher);
                                }
                            }
                            DispatchJob::OverflowResync => {
                                if dispatcher.finish_overflow() {
                                    dispatcher.notify.notify_one();
                                }
                            }
                        }
                        return;
                    }
                };

                match job {
                    DispatchJob::Key(key, change, force_resync) => {
                        handle_change(Arc::clone(&key), *change, force_resync).await;
                        if dispatcher.finish_key(&key) {
                            debounce_notify(&dispatcher);
                        }
                    }
                    DispatchJob::OverflowResync => {
                        resync_local_conversations().await;
                        if dispatcher.finish_overflow() {
                            dispatcher.notify.notify_one();
                        }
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
    match dispatcher.enqueue(change) {
        NotifyAction::None => {}
        NotifyAction::Immediate => dispatcher.notify.notify_one(),
        NotifyAction::Debounce => debounce_notify(dispatcher),
    }
}
