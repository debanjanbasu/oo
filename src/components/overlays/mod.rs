//! Overlay components: toasts, banners, modals, post-registration.

use dioxus::prelude::*;

pub mod activity_bar;
pub mod activity_modal;
pub mod activity_timeline_row;
pub mod error_toast;
pub mod post_register;

static SHOW_ACTIVITY_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub(super) fn activity_modal_visible() -> bool {
    *SHOW_ACTIVITY_MODAL.read()
}

pub fn show_activity_modal() {
    *SHOW_ACTIVITY_MODAL.write() = true;
}

pub fn hide_activity_modal() {
    *SHOW_ACTIVITY_MODAL.write() = false;
}
