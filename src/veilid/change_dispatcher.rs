//! Coalescing dispatcher for DHT `ValueChange` events.
//!
//! Prevents unbounded spawn fan-out by:
//! - limiting concurrent handlers
//! - coalescing duplicate keys while one is already in flight

use std::{
    collections::HashSet,
    sync::{Arc, OnceLock},
};

use dioxus::logger::tracing::warn;
use tokio::sync::{mpsc, Mutex, Semaphore};
use veilid_core::VeilidValueChange;

use crate::{helpers::spawn, veilid::dht_watcher};

const CHANNEL_CAPACITY: usize = 256;
const MAX_CONCURRENT_HANDLERS: usize = 4;

static CHANGE_SENDER: OnceLock<mpsc::Sender<VeilidValueChange>> = OnceLock::new();

pub fn init() {
    CHANGE_SENDER.get_or_init(|| {
        let (tx, mut rx) = mpsc::channel::<VeilidValueChange>(CHANNEL_CAPACITY);
        let in_flight = Arc::new(Mutex::new(HashSet::<String>::new()));
        let permits = Arc::new(Semaphore::new(MAX_CONCURRENT_HANDLERS));

        spawn(async move {
            while let Some(change) = rx.recv().await {
                let key = change.key.to_string();
                {
                    let mut keys = in_flight.lock().await;
                    if !keys.insert(key.clone()) {
                        continue;
                    }
                }

                let in_flight = Arc::clone(&in_flight);
                let permits = Arc::clone(&permits);
                spawn(async move {
                    let permit = match permits.acquire_owned().await {
                        Ok(permit) => permit,
                        Err(e) => {
                            warn!("Failed to acquire change-dispatch permit: {e}");
                            in_flight.lock().await.remove(&key);
                            return;
                        }
                    };

                    dht_watcher::handle_dht_change(change).await;
                    drop(permit);

                    in_flight.lock().await.remove(&key);
                });
            }
        });

        tx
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
