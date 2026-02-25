//! Biometric authentication toggle sub-component.

use crate::{helpers::biometric, models::user, USER};
use dioxus::prelude::*;

#[component]
pub(super) fn BiometricToggle(
    username: String,
    mut bio_enabled: Signal<bool>,
) -> Element {
    rsx! {
        ul { class: "list bg-base-100 rounded-box shadow-md",
            li { class: "list-row",
                div { class: "list-col-grow",
                    div { "Biometric Authentication" }
                    div { class: "text-xs opacity-60", "Use biometrics for quick access" }
                }
                input {
                    r#type: "checkbox",
                    class: "toggle toggle-primary",
                    checked: bio_enabled(),
                    oninput: {
                        move |ev| {
                            let checked = ev.checked();
                            let name = username.clone();
                            async move {
                                // Verify identity before enabling; disabling needs no prompt.
                                if checked && !biometric::authenticate_async("Confirm to enable biometrics").await {
                                    return Ok(());
                                }
                                bio_enabled.set(checked);
                                let updated = user::update_biometrics(&name, checked).await?;
                                USER.with_mut(|u| {
                                    if let Some(u) = u.as_mut() {
                                        u.set_pin_hash(updated.pin_hash());
                                        u.set_biometrics_enabled(updated.biometrics_enabled());
                                    }
                                });
                                Ok(())
                            }
                        }
                    }
                }
            }
        }
    }
}
