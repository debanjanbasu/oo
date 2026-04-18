//! Veilid update callback and nonblocking ingress workers.

use std::{
    collections::{HashMap, VecDeque},
    mem,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use dioxus::{
    logger::tracing::{info, warn},
    prelude::ReadableExt,
};
use tokio::sync::{
    Notify, Semaphore, mpsc,
    watch::{self, Receiver},
};
use veilid_core::{
    ValueSubkeyRangeSet, VeilidAppMessage, VeilidRouteChange, VeilidStateAttachment,
    VeilidStateConfig, VeilidStateNetwork, VeilidUpdate, VeilidValueChange,
};

use crate::{
    NETWORK_STATUS, USER,
    chat::{
        local_store,
        manager::{is_watched_conversation, reestablish_watches, renew_watch},
        manifest::{ConvSubkey, ConversationRoster},
        record,
        signal::{handle_app_message, handle_dead_routes, publish_local_route},
        watcher as chat_watcher,
    },
    config,
    helpers::{network::NetworkStatus as AppNetworkStatus, spawn},
    storage::background_errors::report_nonfatal,
    sync::{orchestrator, queue as sync_queue},
    user::{ctx::UserCtx, watcher as user_watcher},
    veilid::change_dispatcher,
};

const APP_MESSAGE_BUFFER: usize = config::dispatcher::CHANNEL_CAPACITY * 4;
const ROUTE_CHANGE_BUFFER: usize = config::dispatcher::CHANNEL_CAPACITY;

/// Clearable update ingress — replaced on each Veilid init cycle.
static UPDATE_INGRESS: Mutex<Option<Arc<UpdateIngress>>> = Mutex::new(None);

struct UpdateIngress {
    closed: AtomicBool,
    shutdown_tx: watch::Sender<bool>,
    app_message_tx: mpsc::Sender<VeilidAppMessage>,
    route_change_tx: mpsc::Sender<VeilidRouteChange>,
    attachment_tx: watch::Sender<Option<VeilidStateAttachment>>,
    network_tx: watch::Sender<Option<VeilidStateNetwork>>,
    config_tx: watch::Sender<Option<VeilidStateConfig>>,
    value_changes: Arc<ValueChangeIngress>,
}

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

struct ValueChangeIngress {
    state: Mutex<DirtyValueState>,
    notify: Notify,
}

impl UpdateIngress {
    fn new() -> Arc<Self> {
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let (app_message_tx, app_message_rx) = mpsc::channel(APP_MESSAGE_BUFFER);
        let (route_change_tx, route_change_rx) = mpsc::channel(ROUTE_CHANGE_BUFFER);
        let (attachment_tx, attachment_rx) = watch::channel(None);
        let (network_tx, network_rx) = watch::channel(None);
        let (config_tx, config_rx) = watch::channel(None);
        let value_changes = Arc::new(ValueChangeIngress::new());

        spawn_app_message_worker(app_message_rx, shutdown_rx.clone());
        spawn_route_change_worker(route_change_rx, shutdown_rx.clone());
        spawn_attachment_worker(attachment_rx, shutdown_rx.clone());
        spawn_network_worker(network_rx, shutdown_rx.clone());
        spawn_config_worker(config_rx, shutdown_rx.clone());
        spawn_value_change_supervisor(Arc::clone(&value_changes), shutdown_rx);

        Arc::new(Self {
            closed: AtomicBool::new(false),
            shutdown_tx,
            app_message_tx,
            route_change_tx,
            attachment_tx,
            network_tx,
            config_tx,
            value_changes,
        })
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn shutdown(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.shutdown_tx.send(true);
    }

    fn handle_update(&self, update: VeilidUpdate) {
        if self.is_closed() {
            return;
        }

        match update {
            VeilidUpdate::AppMessage(message) => match self.app_message_tx.try_send(*message) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    report_try_send_failure("app message", false);
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    report_try_send_failure("app message", true);
                }
            },
            VeilidUpdate::Attachment(attachment) => {
                self.attachment_tx.send_replace(Some(*attachment));
            }
            VeilidUpdate::ValueChange(change) => {
                let change = *change;
                let key = change.key.to_string();
                if is_local_value_change(&key) {
                    self.value_changes.enqueue(change);
                } else {
                    change_dispatcher::enqueue(change);
                }
            }
            VeilidUpdate::RouteChange(change) => match self.route_change_tx.try_send(*change) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    report_try_send_failure("route change", false);
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    report_try_send_failure("route change", true);
                }
            },
            VeilidUpdate::Network(network) => {
                self.network_tx.send_replace(Some(*network));
            }
            VeilidUpdate::Config(config) => {
                self.config_tx.send_replace(Some(*config));
            }
            VeilidUpdate::Shutdown => self.shutdown(),
            VeilidUpdate::Log(_) | VeilidUpdate::AppCall(_) => {}
        }
    }
}

impl ValueChangeIngress {
    fn new() -> Self {
        Self {
            state: Mutex::new(DirtyValueState::default()),
            notify: Notify::new(),
        }
    }

    fn enqueue(&self, change: VeilidValueChange) {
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

pub(super) fn install_update_ingress() {
    let ingress = UpdateIngress::new();
    let mut guard = UPDATE_INGRESS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(existing) = guard.replace(ingress) {
        existing.shutdown();
    }
}

pub(super) fn clear_update_ingress() {
    let ingress = {
        let mut guard = UPDATE_INGRESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.take()
    };
    if let Some(ingress) = ingress {
        ingress.shutdown();
    }
}

pub(super) fn update_callback(update: VeilidUpdate) {
    let ingress = {
        let guard = UPDATE_INGRESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().cloned()
    };
    if let Some(ingress) = ingress {
        ingress.handle_update(update);
    }
}

fn spawn_app_message_worker(
    mut receiver: mpsc::Receiver<VeilidAppMessage>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                maybe_message = receiver.recv() => {
                    let Some(message) = maybe_message else {
                        break;
                    };
                    handle_app_message(message.message(), message.sender());
                }
            }
        }
    });
}

fn spawn_route_change_worker(
    mut receiver: mpsc::Receiver<VeilidRouteChange>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                maybe_change = receiver.recv() => {
                    let Some(change) = maybe_change else {
                        break;
                    };
                    let dead = &change.dead_routes;
                    let dead_remote = &change.dead_remote_routes;
                    if !dead.is_empty() || !dead_remote.is_empty() {
                        handle_dead_routes(dead, dead_remote).await;
                    }
                }
            }
        }
    });
}

fn spawn_attachment_worker(
    mut receiver: Receiver<Option<VeilidStateAttachment>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let latest = receiver.borrow_and_update().clone();
                    if let Some(attachment) = latest {
                        handle_attachment(attachment).await;
                    }
                }
            }
        }
    });
}

fn spawn_network_worker(
    mut receiver: Receiver<Option<VeilidStateNetwork>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let latest = receiver.borrow_and_update().clone();
                    if let Some(network) = latest {
                        handle_network(&network);
                    }
                }
            }
        }
    });
}

fn spawn_config_worker(
    mut receiver: Receiver<Option<VeilidStateConfig>>,
    mut shutdown_rx: Receiver<bool>,
) {
    spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow_and_update() {
                        break;
                    }
                }
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    drop(receiver.borrow_and_update().clone());
                }
            }
        }
    });
}

fn spawn_value_change_supervisor(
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

fn report_try_send_failure(kind: &'static str, closed: bool) {
    if closed {
        warn!("Veilid {kind} worker closed before update was handled");
        return;
    }
    report_nonfatal(
        "veilid.core.updates",
        "Veilid update ingress saturated",
        kind,
    );
}

async fn handle_value_change(change: VeilidValueChange, force_resync: bool) {
    let key: Arc<str> = change.key.to_string().into();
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

fn handle_network(network: &VeilidStateNetwork) {
    info!(
        "Network state update: started={}, bps_down={}, bps_up={}, peers={}",
        network.started,
        network.bps_down.as_u64(),
        network.bps_up.as_u64(),
        network.peers.len(),
    );
}

async fn handle_attachment(attachment: VeilidStateAttachment) {
    *NETWORK_STATUS.write() = AppNetworkStatus::from_attachment(&attachment);

    // Wake background tasks that react to network changes (e.g. trainer)
    orchestrator::NETWORK_CHANGED.notify_waiters();

    if attachment.state.is_attached() && attachment.public_internet_ready {
        // Auto-retry dead-lettered ops on network reconnect (D6 fix).
        if let Err(e) = crate::sync::pending_ops::retry_all_dead_letters().await {
            report_nonfatal(
                "veilid.core.updates",
                "Failed to retry dead-lettered ops on reconnect",
                e,
            );
        }
        // Retry conversations that failed to hydrate during pairing (D5 fix).
        crate::chat::record::retry_failed_hydrations().await;
        sync_queue::get_sync_queue().notify_enqueue();
        reestablish_watches().await;
        publish_local_route().await;
    }
}
