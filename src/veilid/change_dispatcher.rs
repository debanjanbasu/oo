//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use tokio::sync::{Semaphore, mpsc};
use veilid_core::VeilidValueChange;

use crate::{
    chat::manager::{is_watched_conversation, renew_watch},
    helpers::spawn,
    storage::background_errors::report_nonfatal,
    user::watcher,
};

use crate::config;

static CHANGE_SENDER: OnceLock<mpsc::Sender<VeilidValueChange>> = OnceLock::new();

pub fn init() {
    CHANGE_SENDER.get_or_init(|| {
        let (tx, mut rx) = mpsc::channel::<VeilidValueChange>(config::dispatcher::CHANNEL_CAPACITY);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel::<Arc<str>>();
        let permits = Arc::new(Semaphore::new(config::dispatcher::MAX_CONCURRENT_HANDLERS));

        spawn(async move {
            let mut keys = HashMap::<Arc<str>, Option<VeilidValueChange>>::new();
            loop {
                tokio::select! {
                    maybe_change = rx.recv() => {
                        let Some(change) = maybe_change else {
                            break;
                        };
                        let key: Arc<str> = change.key.to_string().into();
                        if change.count == 0 && is_watched_conversation(&key) {
                            let k = Arc::clone(&key);
                            spawn(async move { renew_watch(&k).await; });
                        }
                        if let Some(pending) = keys.get_mut(&*key) {
                            // Merge subkeys from the new change into the pending one
                            // so subkey info isn't lost when coalescing.
                            if let Some(existing) = pending {
                                existing.subkeys = existing.subkeys.union(&change.subkeys);
                            } else {
                                *pending = Some(change);
                            }
                            continue;
                        }
                        keys.insert(key.clone(), None);
                        spawn_handler(change, key, done_tx.clone(), Arc::clone(&permits));
                    }

                    maybe_done = done_rx.recv() => {
                        let Some(key) = maybe_done else {
                            break;
                        };
                        let Some(slot) = keys.get_mut(&key) else {
                            continue;
                        };
                        let Some(next_change) = slot.take() else {
                            keys.remove(&key);
                            continue;
                        };
                        spawn_handler(next_change, key, done_tx.clone(), Arc::clone(&permits));
                    }
                }
            }
        });

        tx
    });
}

fn spawn_handler(
    change: VeilidValueChange,
    key: Arc<str>,
    done_tx: mpsc::UnboundedSender<Arc<str>>,
    permits: Arc<Semaphore>,
) {
    spawn(async move {
        let permit = match permits.acquire_owned().await {
            Ok(permit) => permit,
            Err(e) => {
                report_nonfatal(
                    "veilid.change_dispatcher",
                    "Failed to acquire change-dispatch permit",
                    e,
                );
                if let Err(e) = done_tx.send(key) {
                    report_nonfatal(
                        "veilid.change_dispatcher",
                        "Done channel closed — DHT change processing may stall",
                        e,
                    );
                }
                return;
            }
        };

        watcher::handle_dht_change(change).await;
        drop(permit);

        if let Err(e) = done_tx.send(key) {
            report_nonfatal(
                "veilid.change_dispatcher",
                "Done channel closed — DHT change processing may stall",
                e,
            );
        }
    });
}

pub fn enqueue(change: VeilidValueChange) {
    let Some(sender) = CHANGE_SENDER.get() else {
        return;
    };

    if let Err(e) = sender.try_send(change) {
        report_nonfatal("veilid.change_dispatcher", "Dropping DHT change event", e);
    }
}
