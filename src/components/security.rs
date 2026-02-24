//! Security settings page — PIN change and biometrics toggle.

use crate::{
    helpers::{biometric, post_register::validate_pin},
    models::user,
    router::Route,
    USER,
};
use dioxus::prelude::*;

/// Security settings: change PIN & toggle biometrics.
#[component]
pub fn Security() -> Element {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };
    let username = use_signal(|| user.username().to_string());
    let mut current_pin = use_signal(String::new);
    let mut new_pin = use_signal(String::new);
    let mut biometrics = use_signal(|| user.biometrics_enabled());
    let stored_pin = use_signal(|| user.pin().to_string());
    drop(user_guard);

    let current_ok = use_memo(move || *current_pin.read() == *stored_pin.read());
    let new_ok = use_memo(move || validate_pin(&new_pin.read()));
    let can_save = use_memo(move || current_ok() && new_ok());
    let nav = use_navigator();

    rsx! {
        div { class: "mx-auto max-w-lg p-4 pb-20 space-y-6",
            // ── Header ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row",
                    span { class: "icon-[line-md--security-twotone]", "aria-hidden": "true" }
                    div { "Security" }
                }
            }

            // ── Change PIN ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "p-4 pb-0 text-xs opacity-60 tracking-wide", "Change PIN" }
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow gap-2 text-sm",
                        div {
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    inputmode: "numeric",
                                    placeholder: "Current PIN",
                                    value: current_pin,
                                    required: true,
                                    pattern: "[0-9]{{6,}}",
                                    oninput: move |ev| current_pin.set(ev.value()),
                                }
                            }
                            p { class: "validator-hint",
                                if !current_pin.read().is_empty() && !current_ok() {
                                    span { class: "text-error", "Incorrect PIN" }
                                }
                            }
                        }
                        div {
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    inputmode: "numeric",
                                    placeholder: "New PIN",
                                    value: new_pin,
                                    required: true,
                                    pattern: "[0-9]{{6,}}",
                                    oninput: move |ev| new_pin.set(ev.value()),
                                }
                            }
                            p { class: "validator-hint",
                                if !new_pin.read().is_empty() && !new_ok() {
                                    "6 or more digits"
                                }
                            }
                        }
                    }
                }
            }

            // ── Biometrics toggle ──
            if biometric::can_check() {
                ul { class: "list bg-base-100 rounded-box shadow-md",
                    li { class: "list-row",
                        div {
                            div { "Biometric Authentication" }
                            div { class: "text-xs opacity-60", "Fingerprint or face recognition" }
                        }
                        input {
                            r#type: "checkbox",
                            class: "toggle toggle-primary",
                            checked: biometrics,
                            oninput: move |ev| biometrics.set(ev.checked()),
                        }
                    }
                }
            }

            // ── Save ──
            button {
                class: "btn btn-secondary btn-block",
                disabled: !can_save(),
                onclick: move |_| {
                    let pin = new_pin();
                    let bio = biometrics();
                    async move {
                        user::update_security(&username.read(), pin.clone(), bio).await?;
                        USER.with_mut(|u| {
                            if let Some(u) = u.as_mut() {
                                u.set_pin(pin);
                                u.set_biometrics_enabled(bio);
                            }
                        });
                        nav.replace(Route::Account);
                        Ok(())
                    }
                },
                "Save"
            }
        }
    }
}
