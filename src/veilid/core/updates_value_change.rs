use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use dioxus::prelude::ReadableExt;
use tokio::sync::{Notify, Semaphore, watch::Receiver};
use veilid_core::{RecordKey, VeilidValueChange};

use crate::{
    USER,
    chat::{
        local_store,
        manager::{is_watched_conversation, renew_watch, should_renew},
        record, watcher as chat_watcher,
    },
    config,
    helpers::spawn,
    session::epoch::current_epoch,
    storage::background_errors::report_nonfatal,
    user::{ctx::UserCtx, watcher as user_watcher},
    veilid::{
        change_dispatcher::{self, merge_pending_change, needs_forced_resync},
        coalesced_queue::{CoalescedJob, CoalescedState},
    },
};

pub(super) struct ValueChangeIngress {
    state: Mutex<CoalescedState<Arc<str>, VeilidValueChange>>,
    /// Avoids re-formatting the same `RecordKey` on every incoming event.
    key_cache: Mutex<HashMap<RecordKey, Arc<str>>>,
    notify: Notify,
}

impl ValueChangeIngress {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(CoalescedState::default()),
            key_cache: Mutex::new(HashMap::new()),
            notify: Notify::new(),
        }
    }

    pub(super) fn enqueue(&self, change: VeilidValueChange) {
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
        let should_notify = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard
                .enqueue(key, change, force_resync, None, merge_pending_change)
                .notify
        };
        if should_notify {
            self.notify.notify_one();
        }
    }

    fn take_next(&self) -> Option<(Arc<str>, VeilidValueChange, bool)> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match guard.take_next()? {
            CoalescedJob::Item(key, change, force_resync) => Some((key, change, force_resync)),
            CoalescedJob::OverflowResync => {
                unreachable!("overflow resync is disabled for value-change ingress")
            }
        }
    }

    fn finish(&self, key: &Arc<str>) {
        let should_notify = {
            let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            guard.finish_item(key)
        };
        if should_notify {
            self.notify.notify_one();
        }
    }
}

pub(super) fn spawn_value_change_supervisor(
    value_changes: Arc<ValueChangeIngress>,
    mut shutdown_rx: Receiver<bool>,
) {
    let permits = Arc::new(Semaphore::new(config::dispatcher::MAX_CONCURRENT_HANDLERS));
    spawn(async move {
        loop {
            if let Some((key, change, force_resync)) = value_changes.take_next() {
                let permits = Arc::clone(&permits);
                let value_changes = Arc::clone(&value_changes);
                tokio::select! {
                    permit = permits.acquire_owned() => {
                        let Ok(permit) = permit else {
                            report_nonfatal(
                                "veilid.core.updates",
                                "Value-change supervisor semaphore closed",
                                "worker permits unavailable",
                            );
                            break;
                        };
                        spawn(async move {
                            handle_value_change(key.clone(), change, force_resync).await;
                            drop(permit);
                            value_changes.finish(&key);
                        });
                    }
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow_and_update() {
                            break;
                        }
                    }
                }
                continue;
            }

            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                () = value_changes.notify.notified() => {}
            }
        }
    });
}

fn is_local_value_change(key: &str) -> bool {
    if is_watched_conversation(key) {
        return true;
    }
    USER.read()
        .as_ref()
        .is_some_and(|user| user.dht_key() == key)
}

async fn handle_value_change(key: Arc<str>, change: VeilidValueChange, force_resync: bool) {
    if !is_local_value_change(&key) {
        change_dispatcher::enqueue(change);
        return;
    }

    if change.count == 0 && is_watched_conversation(&key) && should_renew(&key) {
        let renew_key = Arc::clone(&key);
        spawn(async move {
            renew_watch(&renew_key).await;
        });
    }

    if force_resync {
        force_resync_value_change(change, &key).await;
        return;
    }

    user_watcher::handle_dht_change(change).await;
}

async fn force_resync_value_change(change: VeilidValueChange, key: &Arc<str>) {
    if is_watched_conversation(key)
        && let Some(ctx) = UserCtx::try_current()
    {
        match local_store::load_for_account(&ctx.account_id, key).await {
            Ok(conv) => {
                let subkeys = record::full_conversation_subkeys(conv.roster.members.len());
                chat_watcher::handle_conversation_change(
                    Arc::clone(key),
                    subkeys,
                    current_epoch(),
                )
                .await;
                return;
            }
            Err(e) => report_nonfatal(
                "veilid.core.updates",
                "Failed to load local conversation for forced resync",
                format!("{key}: {e}"),
            ),
        }
    }

    user_watcher::handle_dht_change(change).await;
}
