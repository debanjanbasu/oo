//! Security settings page with PIN, biometric, and password management.

mod biometric_toggle;
mod password_change;
mod pin_change;

use crate::{user::{crypto::biometric, User}, USER};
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
    if USER.read().is_none() {
        return rsx! {};
    }

    let username = use_memo(|| {
        USER.read()
            .as_ref()
            .map_or_else(String::new, |u| u.username().to_string())
    });
    let is_bio_available = biometric::can_check();

    let bio_enabled = use_memo(|| {
        USER.read()
            .as_ref()
            .is_some_and(User::biometrics_enabled)
    });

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
