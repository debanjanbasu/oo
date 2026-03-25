//! Biometric authentication toggle sub-component.

use crate::{helpers::biometric, models::user, USER};
use dioxus::prelude::*;

#[component]
pub(super) fn BiometricToggle(username: ReadSignal<String>, mut bio_enabled: Signal<bool>) -> Element {
    let mut toggle_error = use_signal(|| None::<String>);

    rsx! {
        ul { class: "list bg-base-100 rounded-box shadow-md",
            li { class: "list-row",
                div { class: "list-col-grow",
                    div { "Biometric Authentication" }
                    div { "Use biometrics for quick access" }
                    if let Some(ref err) = *toggle_error.read() {
                        p { class: "text-error mt-1", "{err}" }
                    }
                }
                input {
                    r#type: "checkbox",
                    class: "toggle toggle-sm toggle-primary",
                    checked: bio_enabled(),
                    oninput: {
                        move |ev| {
                            let checked = ev.checked();
                            let name = username();
                            async move {
                                toggle_error.set(None);
                                // Verify identity before both enabling and disabling.
                                let prompt = if checked {
                                    "Confirm to enable biometrics"
                                } else {
                                    "Confirm to disable biometrics"
                                };
                                if !biometric::authenticate_async(prompt).await {
                                    return Ok(());
                                }
                                let previous = bio_enabled();
                                bio_enabled.set(checked);
                                match user::update_biometrics(&name, checked).await {
                                    Ok(updated) => {
                                        USER.with_mut(|u| {
                                            if let Some(u) = u.as_mut() {
                                                u.set_pin_hash(updated.pin_hash());
                                                u.set_biometrics_enabled(updated.biometrics_enabled());
                                            }
                                        });
                                    }
                                    Err(e) => {
                                        // Rollback on failure
                                        bio_enabled.set(previous);
                                        toggle_error.set(Some(e.to_string()));
                                    }
                                }
                                Ok(())
                            }
                        }
                    }
                }
            }
        }
    }
}
