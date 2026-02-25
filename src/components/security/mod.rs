//! Security settings page with PIN, biometric, and password management.

mod biometric_toggle;
mod password_change;
mod pin_change;

use crate::{helpers::biometric, USER};
use dioxus::prelude::*;

#[component]
pub fn Security() -> Element {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };

    let username = user.username().to_string();
    let stored_pin = user.pin().to_string();
    let is_bio_available = biometric::can_check();
    let bio_initial = user.biometrics_enabled();
    drop(user_guard);

    let bio_enabled = use_signal(|| bio_initial);

    rsx! {
        div { class: "mx-auto max-w-lg p-4 pb-20 space-y-6",
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row",
                    span { class: "icon-[line-md--security-twotone]", "aria-hidden": "true" }
                    div { "Security Settings" }
                }
            }
            pin_change::PinChange {
                username: username.clone(),
                stored_pin: stored_pin.clone(),
                bio_enabled,
            }
            if is_bio_available {
                biometric_toggle::BiometricToggle {
                    username: username.clone(),
                    stored_pin,
                    bio_enabled,
                }
            }
            password_change::PasswordChange { username }
        }
    }
}
