//! UI component modules. Each sub-module is a Dioxus page or reusable widget.

mod auth;
mod features;
pub mod overlays;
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
    overlays::activity_bar::ActivityBar,
    overlays::activity_modal::ActivityModal,
    overlays::error_toast::ErrorToast,
    overlays::post_register::{PostRegister, PostRegisterCatchAll},
    settings::account::Account,
    settings::profile::Profile,
    settings::security::Security,
    settings::snapshots::Snapshots,
    shared::CenteredPage,
    shared::glitch_text::GlitchText,
    shared::page_not_found::PageNotFound,
};

pub use overlays::report_overlay_error;
