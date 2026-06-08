//! Reusable UI primitives shared across pages.

pub mod glitch_text;
mod modal_dialog;
pub mod page_not_found;
pub mod placeholder;
mod qr_acquire_buttons;
mod qr_scanner_overlay;
mod qr_share_card;
mod shared_widgets;
mod theme_dropdown;
mod form;

pub use form::{
    FeedbackKind, FormFeedback, render_validated_date,
    render_validated_password, render_validated_pin, use_form_field_manual,
};
pub use modal_dialog::{ModalDialog, close_modal_dialog, use_modal_dialog_id};
pub use qr_acquire_buttons::QrAcquireButtons;
pub use qr_scanner_overlay::QrScannerOverlay;
pub use qr_share_card::QrShareCard;
pub use shared_widgets::{CenteredPage, OrDividerLink};
pub use theme_dropdown::ThemeDropdown;
