//! Overlay components: toasts, banners, modals, post-registration.

use dioxus::prelude::*;

pub mod activity_line;
pub mod error_toast;
pub mod network_status_bar;
pub mod post_register;
pub mod sync_status;

static SHOW_SYNC_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub fn show_sync_modal() {
    *SHOW_SYNC_MODAL.write() = true;
}

pub fn hide_sync_modal() {
    *SHOW_SYNC_MODAL.write() = false;
}
