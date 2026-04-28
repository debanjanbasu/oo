//! Overlay components: toasts, banners, modals, post-registration.

use dioxus::prelude::*;

pub mod activity_bar;
pub mod activity_modal;
mod activity_panels;
pub mod activity_timeline_row;
pub mod deep_link_toast;
pub mod error_toast;
pub mod post_register;

use crate::storage::background_errors::push_background_error;

static SHOW_ACTIVITY_MODAL: GlobalSignal<bool> = Signal::global(|| false);

pub(super) fn activity_modal_visible() -> bool {
    *SHOW_ACTIVITY_MODAL.read()
}

pub(super) fn show_activity_modal() {
    *SHOW_ACTIVITY_MODAL.write() = true;
}

pub(super) fn hide_activity_modal() {
    *SHOW_ACTIVITY_MODAL.write() = false;
}

/// Reports a non-fatal background error. The error is added to the
/// `BACKGROUND_ERRORS` list and the activity bar badge updates, but the modal
/// is NOT forced open — the user opens it at their discretion.
pub fn report_overlay_error(domain: &'static str, message: impl Into<String>) {
    push_background_error(domain, message);
}
