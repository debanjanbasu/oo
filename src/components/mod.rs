//! UI component modules. Each sub-module is a Dioxus page or reusable widget.

mod account;
mod ai;
mod calendar;
mod calls;
mod chat;
mod error_toast;
mod glitch_text;
mod login_signup;
mod offline_banner;
mod page_not_found;
mod pairing;
mod pin_gate;
mod placeholder;
mod post_register;
mod profile;
mod security;
pub mod shared;
mod sync_status;
pub mod sync_toast;
mod totp;

pub use {
    account::Account, ai::Ai, calendar::Calendar, calls::Calls, chat::Chat,
    error_toast::ErrorToast, glitch_text::GlitchText, login_signup::LoginSignup,
    login_signup::LoginSignupCatchAll, offline_banner::OfflineBanner, page_not_found::PageNotFound, pairing::Pairing,
    pin_gate::PinGate,
    post_register::PostRegister, post_register::PostRegisterCatchAll, profile::Profile,
    security::Security,
    shared::CenteredPage,
    sync_status::SyncStatusModal,
    sync_toast::SyncToast,
    totp::Totp,
};
