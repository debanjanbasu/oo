// #![recursion_limit = "256"]
#![allow(clippy::useless_format)]
// try_blocks is used in wasm-only modules (e.g. qr_scanner_wasm.rs).
#![cfg_attr(target_arch = "wasm32", feature(try_blocks))]

//! Application entry point. Boots the Dioxus runtime and global state.

mod app;
mod chat;
mod components;
mod compression;
pub(crate) mod config;
mod helpers;
mod models;
pub(crate) mod platform;
mod router;
mod session;
mod storage;
mod sync;
mod user;
mod veilid;

#[cfg(target_os = "android")]
use android_veilid_init as _;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, RwLock},
};

use crate::{
    chat::conversation::ConversationMetaSnapshot, helpers::network::NetworkStatus,
    router::nav_item::NavItemData, user::User,
};
use dioxus::{logger, logger::tracing::Level, prelude::*};

pub(crate) const FAVICON: Asset = asset!("/assets/favicon.ico");
pub(crate) const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
pub(crate) const FONT_WOFF2: Asset = asset!("/assets/fonts/3270-Regular.woff2");

/// The currently authenticated user, or `None` if no session is active.
static USER: GlobalSignal<Option<User>> = Signal::global(|| None);
/// User-reordered navigation bar items.
static NAV_BAR_ITEMS: GlobalSignal<Vec<NavItemData>> = Signal::global(Vec::new);
/// Route the user was last viewing, restored on next session.
static LAST_ACTIVE_ROUTE: GlobalSignal<String> = Signal::global(String::new);
/// UI theme preference: `"system"` (default), `"light"`, or `"dark"`.
static THEME: GlobalSignal<String> = Signal::global(|| "system".to_owned());
/// Network connectivity status for offline-first behavior.
static NETWORK_STATUS: GlobalSignal<NetworkStatus> = Signal::global(NetworkStatus::default);

/// Active conversations with cached state (roster, key, member index).
/// Replaces the previous `HashSet<String>` with richer per-conversation data.
static CONV_MANAGER: LazyLock<RwLock<chat::manager::ConversationManager>> =
    LazyLock::new(|| RwLock::new(chat::manager::ConversationManager::default()));

/// Latest conversation metadata snapshot for watched records.
/// Updated by `dht_watcher` when `ValueChange` fires for a watched record.
static CONVERSATION_META: GlobalSignal<HashMap<Arc<str>, ConversationMetaSnapshot>> =
    Signal::global(HashMap::new);

fn main() {
    if logger::init(Level::INFO).is_err() {
        // Logger may already be initialized by host/runtime.
    }

    launch(app::shell::App);
}
