//! Veilid update callback and nonblocking ingress workers.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use dioxus::logger::tracing::warn;
use tokio::sync::{mpsc, watch};
use veilid_core::{
    VeilidAppMessage, VeilidRouteChange, VeilidStateAttachment, VeilidStateConfig,
    VeilidStateNetwork, VeilidUpdate,
};

use crate::config;

#[path = "updates_value_change.rs"]
mod value_change;
#[path = "updates_workers.rs"]
mod workers;

use value_change::{ValueChangeIngress, spawn_value_change_supervisor};
use workers::{
    spawn_app_message_worker, spawn_attachment_worker, spawn_config_worker, spawn_network_worker,
    spawn_route_change_worker,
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

    fn shutdown(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = self.shutdown_tx.send(true);
    }

    fn handle_update(&self, update: VeilidUpdate) {
        if self.closed.load(Ordering::Acquire) {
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
                self.value_changes.enqueue(*change);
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

fn report_try_send_failure(kind: &'static str, closed: bool) {
    if closed {
        warn!("Veilid {kind} worker closed before update was handled");
        return;
    }
    warn!("Veilid update ingress saturated for {kind}");
}
