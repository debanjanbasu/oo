//! UI component modules. Each sub-module is a Dioxus page or reusable widget.

mod auth;
mod features;
mod overlays;
mod settings;
pub mod shared;

pub use {
    auth::login_signup::{LoginSignup, LoginSignupCatchAll},
    auth::pairing::Pairing,
    auth::pin_gate::PinGate,
    features::ai::Ai,
    features::calendar::Calendar,
    features::calls::Calls,
    features::chat::Chat,
    features::chat::ChatConversation,
    features::totp::Totp,
    overlays::error_toast::ErrorToast,
    overlays::network_status_bar::NetworkStatusBar,
    overlays::post_register::{PostRegister, PostRegisterCatchAll},
    overlays::sync_status::SyncStatusModal,
    overlays::sync_toast::SyncToast,
    settings::account::Account,
    settings::profile::Profile,
    settings::security::Security,
    shared::glitch_text::GlitchText,
    shared::page_not_found::PageNotFound,
    shared::CenteredPage,
};

// Re-export sync_toast module publicly for external access (e.g. dht_watcher).
pub use overlays::sync_toast;
