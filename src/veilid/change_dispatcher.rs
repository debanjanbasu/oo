//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight

use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

use dioxus::logger::tracing::warn;
use tokio::sync::{mpsc, Semaphore};
use veilid_core::VeilidValueChange;

use crate::{helpers::spawn, veilid::dht_watcher};

const CHANNEL_CAPACITY: usize = 256;
const MAX_CONCURRENT_HANDLERS: usize = 4;

static CHANGE_SENDER: OnceLock<mpsc::Sender<VeilidValueChange>> = OnceLock::new();

pub fn init() {
    CHANGE_SENDER.get_or_init(|| {
        let (tx, mut rx) = mpsc::channel::<VeilidValueChange>(CHANNEL_CAPACITY);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel::<String>();
        let permits = Arc::new(Semaphore::new(MAX_CONCURRENT_HANDLERS));

        spawn(async move {
            let mut keys = HashMap::<String, Option<VeilidValueChange>>::new();
            loop {
                tokio::select! {
                    maybe_change = rx.recv() => {
                        let Some(change) = maybe_change else {
                            break;
                        };
                        let key = change.key.to_string();
                        if let Some(pending) = keys.get_mut(&key) {
                            *pending = Some(change);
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
    key: String,
    done_tx: mpsc::UnboundedSender<String>,
    permits: Arc<Semaphore>,
) {
    spawn(async move {
        let permit = match permits.acquire_owned().await {
            Ok(permit) => permit,
            Err(e) => {
                warn!("Failed to acquire change-dispatch permit: {e}");
                if let Err(send_err) = done_tx.send(key) {
                    warn!("Failed to notify change-dispatch completion: {send_err}");
                }
                return;
            }
        };

        dht_watcher::handle_dht_change(change).await;
        drop(permit);

        if let Err(e) = done_tx.send(key) {
            warn!("Failed to notify change-dispatch completion: {e}");
        }
    });
}

pub fn enqueue(change: VeilidValueChange) {
    let Some(sender) = CHANGE_SENDER.get() else {
        return;
    };

    if let Err(e) = sender.try_send(change) {
        warn!("Dropping DHT change event: {e}");
    }
}
