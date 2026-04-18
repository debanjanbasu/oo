//! Reusable UI primitives shared across pages.

pub mod glitch_text;
pub mod modal_dialog;
pub mod page_not_found;
pub mod placeholder;
pub mod qr_acquire_buttons;
pub mod qr_scanner_overlay;
pub mod qr_share_card;
mod shared_widgets;
pub mod theme_dropdown;

pub use modal_dialog::{ModalDialog, close_modal_dialog, use_modal_dialog_id};
pub use qr_acquire_buttons::QrAcquireButtons;
pub use qr_scanner_overlay::QrScannerOverlay;
pub use qr_share_card::QrShareCard;
pub use shared_widgets::{CenteredPage, OrDividerLink};
pub use theme_dropdown::ThemeDropdown;
