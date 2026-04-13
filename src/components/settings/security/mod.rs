//! Security settings page with PIN, biometric, and password management.

mod biometric_toggle;
mod password_change;
mod pin_change;

use crate::{
    USER,
    user::{User, crypto::biometric},
};
use dioxus::prelude::*;

/// Shared draft state for credential-change forms (password, PIN).
#[derive(Default)]
pub(super) struct CredentialDraft {
    pub cur: String,
    pub next: String,
    pub confirm: String,
    pub state: FormState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum FormState {
    #[default]
    Editing,
    Submitting,
    Saved,
    Error {
        message: &'static str,
    },
}

#[component]
pub fn Security() -> Element {
    // C-P2: single USER read via one memo; two derived memos avoid repeating the read.
    let user_data = use_memo(|| {
        USER.read()
            .as_ref()
            .map(|u| (u.username().to_string(), User::biometrics_enabled(u)))
    });
    let is_bio_available = biometric::can_check();
    let username = use_memo(move || user_data().map_or_else(String::new, |(u, _)| u));
    let bio_enabled = use_memo(move || user_data().is_some_and(|(_, b)| b));

    if user_data().is_none() {
        return rsx! {};
    }

    rsx! {
        div { class: "mx-auto max-w-sm p-4 pb-20 space-y-6",
            ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
                li { class: "list-row",
                    span { class: "icon-[line-md--security-twotone]", "aria-hidden": "true" }
                    div { "Security Settings" }
                }
            }
            pin_change::PinChange {
                username,
                bio_enabled,
            }
            password_change::PasswordChange { username }
            if is_bio_available {
                biometric_toggle::BiometricToggle {
                    username,
                    bio_enabled,
                }
            }
        }
    }
}
