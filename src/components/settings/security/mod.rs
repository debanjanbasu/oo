//! Security settings page with PIN, biometric, and password management.

mod biometric_toggle;
mod password_change;
mod pin_change;

use crate::{helpers::biometric, USER};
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
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };

    let username = use_signal(|| user.username().to_string());
    let is_bio_available = biometric::can_check();
    drop(user_guard);

    let bio_enabled = use_memo(|| {
        USER.read()
            .as_ref()
            .map(|u| u.biometrics_enabled())
            .unwrap_or(false)
    });

    rsx! {
        div { class: "mx-auto max-w-md p-4 pb-20 space-y-6 text-xs",
            ul { class: "list bg-base-100 rounded-box shadow-md",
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
