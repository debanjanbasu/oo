//! Overlay components: toasts, banners, modals, post-registration.

use dioxus::prelude::*;

pub mod error_toast;
pub mod network_status_bar;
pub mod offline_banner;
pub mod post_register;
pub mod sync_status;
pub mod sync_toast;

static SHOW_SYNC_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub fn show_sync_modal() {
    *SHOW_SYNC_MODAL.write() = true;
}

pub fn hide_sync_modal() {
    *SHOW_SYNC_MODAL.write() = false;
}
