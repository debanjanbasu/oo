//! Biometric authentication toggle sub-component.

use crate::{
    helpers::sync::background_errors::report_nonfatal,
    user::crypto::biometric,
    user,
    USER,
};
use dioxus::prelude::*;

#[component]
pub(super) fn BiometricToggle(username: ReadSignal<String>, bio_enabled: Memo<bool>) -> Element {
    let mut toggle_error = use_signal(|| None::<String>);

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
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
                    class: "toggle toggle-primary",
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
                                        report_nonfatal(
                                            "settings.biometric_toggle",
                                            "Failed to update biometric setting",
                                            format!("{name}: {e}"),
                                        );
                                        toggle_error.set(Some(
                                            "Unable to update biometric setting right now. Please try again."
                                                .to_string(),
                                        ));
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
