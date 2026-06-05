//! Biometric authentication toggle sub-component.

use crate::{storage::background_errors::report_nonfatal, user, user::crypto::biometric};
use dioxus::prelude::*;

#[component]
pub(super) fn BiometricToggle(username: ReadSignal<String>, bio_enabled: Memo<bool>) -> Element {
    let mut toggle_error = use_signal(|| None::<String>);
    let mut checked = use_signal(&*bio_enabled);

    // Keep the controlled signal in sync with the upstream memo (e.g. after
    // a successful change from another device).
    use_effect(move || {
        let enabled = bio_enabled();
        if checked() != enabled {
            checked.set(enabled);
        }
    });

    rsx! {
        ul { class: "list bg-base-200 rounded-box shadow-md [font-size:0.75rem]",
            li { class: "list-row",
                div { class: "list-col-grow",
                    div { "Biometric Authentication" }
                    div { "Use biometrics for quick access" }
                    if let Some(ref err) = *toggle_error.read() {
                        p { class: "text-error mt-1", "{err.to_string()}" }
                    }
                }
                input {
                    r#type: "checkbox",
                    class: "toggle toggle-primary",
                    checked: checked(),
                    oninput: {
                        move |ev| {
                            let desired = ev.checked();
                            let name = username();
                            async move {
                                toggle_error.set(None);
                                // Optimistically flip the toggle.
                                checked.set(desired);
                                // Verify identity before both enabling and disabling.
                                let prompt = if desired {
                                    "Confirm to enable biometrics"
                                } else {
                                    "Confirm to disable biometrics"
                                };
                                if !biometric::authenticate_async(prompt).await {
                                    // Auth cancelled — revert.
                                    checked.set(!desired);
                                    return Ok(());
                                }
                                match user::update_biometrics(&name, desired).await {
                                    Ok(updated) => {
                                        crate::session::phase::mutate_authenticated_user(|u| {
                                            u.set_pin_hash(updated.pin_hash());
                                            u.set_biometrics_enabled(updated.biometrics_enabled());
                                        });
                                    }
                                    Err(e) => {
                                        // Revert on failure.
                                        checked.set(!desired);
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
