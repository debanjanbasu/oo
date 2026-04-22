use std::{
    collections::{HashMap, VecDeque},
    mem,
    sync::{Arc, Mutex, PoisonError},
};

use dioxus::prelude::ReadableExt;
use tokio::sync::{Notify, Semaphore, watch::Receiver};
use veilid_core::{ValueSubkeyRangeSet, VeilidValueChange};

use crate::{
    USER,
    chat::{
        local_store,
        manager::{is_watched_conversation, renew_watch},
        manifest::{ConvSubkey, ConversationRoster},
        record, watcher as chat_watcher,
    },
    config,
    helpers::spawn,
    storage::background_errors::report_nonfatal,
    user::{ctx::UserCtx, watcher as user_watcher},
    veilid::change_dispatcher,
};

#[derive(Default)]
struct DirtyValueState {
    queue: VecDeque<Arc<str>>,
    entries: HashMap<Arc<str>, DirtyValueEntry>,
}

#[derive(Default)]
struct DirtyValueEntry {
    pending: Option<VeilidValueChange>,
    queued: bool,
    in_flight: bool,
    force_resync: bool,
}

pub(super) struct ValueChangeIngress {
    state: Mutex<DirtyValueState>,
    notify: Notify,
}

impl ValueChangeIngress {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(DirtyValueState::default()),
            notify: Notify::new(),
        }
    }

    pub(super) fn enqueue(&self, change: VeilidValueChange) {
        let key: Arc<str> = change.key.to_string().into();
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut should_notify = false;
        {
            let entry = guard.entries.entry(Arc::clone(&key)).or_default();
            entry.force_resync |= needs_forced_resync(&change);
            merge_pending_change(&mut entry.pending, change);
            if !entry.queued && !entry.in_flight {
                entry.queued = true;
                should_notify = true;
            }
        }
        if should_notify {
            guard.queue.push_back(key);
        }
        drop(guard);
        if should_notify {
            self.notify.notify_one();
        }
    }

    fn take_next(&self) -> Option<(Arc<str>, VeilidValueChange, bool)> {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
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
                    job = Some((Arc::clone(&key), change, mem::take(&mut entry.force_resync)));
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
        None
    }

    fn finish(&self, key: &Arc<str>) {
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
                            handle_value_change(change, force_resync).await;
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

async fn handle_value_change(change: VeilidValueChange, force_resync: bool) {
    let key: Arc<str> = change.key.to_string().into();
    if !is_local_value_change(&key) {
        change_dispatcher::enqueue(change);
        return;
    }

    if change.count == 0 && is_watched_conversation(&key) {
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

async fn force_resync_value_change(change: VeilidValueChange, key: &str) {
    if is_watched_conversation(key)
        && let Some(ctx) = UserCtx::try_current()
    {
        match local_store::load_for_account(&ctx.account_id, key).await {
            Ok(conv) => {
                let subkeys = full_conversation_subkeys(conv.roster.members.len());
                chat_watcher::handle_conversation_change(
                    key.to_string(),
                    subkeys,
                    crate::session::epoch::current_epoch(),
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

fn full_conversation_subkeys(member_count: usize) -> ValueSubkeyRangeSet {
    if member_count == 0 {
        return ValueSubkeyRangeSet::single(ConversationRoster::SUBKEY);
    }
    ValueSubkeyRangeSet::single(ConversationRoster::SUBKEY).union(
        &ValueSubkeyRangeSet::single_range(
            record::member_feed_subkey(0),
            record::member_page_subkey(member_count - 1),
        ),
    )
}
