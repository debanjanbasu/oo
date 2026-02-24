//! Security settings page.
//! Minimal UI focusing on password management. PIN management is only
//! available on devices without biometric security.

use crate::{
    helpers::{biometric, login_signup::validate_password, post_register::validate_pin},
    models::user,
    USER,
};
use dioxus::prelude::*;

#[derive(Default)]
struct SecurityDraft {
    cur_pw: String,
    new_pw: String,
    confirm_pw: String,
    pw_saved: bool,
    pw_error: Option<String>,

    cur_pin: String,
    next_pin: String,
    check_pin: String,
    bio_enabled: bool,
    pin_saved: bool,
}

#[component]
pub fn Security() -> Element {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };

    let username = user.username().to_string();
    let stored_pin_val = user.pin().to_string();
    let is_bio_available = biometric::can_check();
    let bio_enabled = user.biometrics_enabled();
    drop(user_guard);

    let mut draft = use_signal(|| SecurityDraft {
        bio_enabled,
        ..Default::default()
    });

    rsx! {
        div { class: "mx-auto max-w-lg p-4 pb-20 space-y-6",
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "list-row",
                    span { class: "icon-[line-md--security-twotone]", "aria-hidden": "true" }
                    div { "Security Settings" }
                }
            }

            // PIN management
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "p-4 pb-0 text-xs opacity-60 tracking-wide", "Device PIN" }
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow gap-2 text-sm",
                        {
                            let d = draft.read();
                            let cur_pin_incorrect = d.cur_pin.len() >= 6 && d.cur_pin != stored_pin_val;
                            rsx! {
                                div { class: "w-full",
                                    label {
                                        class: "input validator w-full",
                                        class: if cur_pin_incorrect { "validator-error" },
                                        input {
                                            r#type: "password",
                                            inputmode: "numeric",
                                            placeholder: "Current PIN",
                                            required: true,
                                            pattern: "[0-9]{{6,}}",
                                            value: d.cur_pin.clone(),
                                            oninput: move |ev| {
                                                draft.write().cur_pin = ev.value();
                                                draft.write().pin_saved = false;
                                            }
                                        }
                                    }
                                    p { class: "validator-hint",
                                        if cur_pin_incorrect {
                                            "Incorrect current PIN"
                                        } else {
                                            "6 or more digits"
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "w-full",
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    inputmode: "numeric",
                                    placeholder: "New PIN",
                                    required: true,
                                    pattern: "[0-9]{{6,}}",
                                    value: draft.read().next_pin.clone(),
                                    oninput: move |ev| draft.write().next_pin = ev.value()
                                }
                            }
                            p { class: "validator-hint", "6 or more digits" }
                        }
                        {
                            let d = draft.read();
                            let pin_mismatch = !d.check_pin.is_empty() && d.check_pin != d.next_pin;
                            rsx! {
                                div { class: "w-full",
                                    label {
                                        class: "input validator w-full",
                                        class: if pin_mismatch { "validator-error" },
                                        input {
                                            r#type: "password",
                                            inputmode: "numeric",
                                            placeholder: "Confirm PIN",
                                            required: true,
                                            pattern: "[0-9]{{6,}}",
                                            value: d.check_pin.clone(),
                                            oninput: {
                                                let name = username.clone();
                                                let stored = stored_pin_val.clone();
                                                move |ev| {
                                                    draft.write().check_pin = ev.value();
                                                    let val = ev.value();
                                                    let name = name.clone();
                                                    let stored = stored.clone();
                                                    async move {
                                                        let (cur, next, bio) = {
                                                            let d = draft.read();
                                                            (d.cur_pin.clone(), d.next_pin.clone(), d.bio_enabled)
                                                        };
                                                        if cur == stored && validate_pin(&next) && val == next
                                                            && user::update_security(&name, &val, bio).await.is_ok() {
                                                                USER.with_mut(|u| {
                                                                    if let Some(u) = u.as_mut() {
                                                                        u.set_pin(&val);
                                                                    }
                                                                });
                                                                let mut d = draft.write();
                                                                d.cur_pin.clear();
                                                                d.next_pin.clear();
                                                                d.check_pin.clear();
                                                                d.pin_saved = true;
                                                            }
                                                        Ok(())
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    p { class: "validator-hint",
                                        if pin_mismatch {
                                            "PINs do not match"
                                        } else {
                                            "6 or more digits"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if draft.read().pin_saved {
                    li { class: "p-4 pt-0 text-success text-xs text-center", "PIN updated ✓" }
                }
            }

            // Biometrics Toggle
            if is_bio_available {
                ul { class: "list bg-base-100 rounded-box shadow-md",
                    li { class: "list-row",
                        div { class: "list-col-grow",
                            div { "Biometric Authentication" }
                            div { class: "text-xs opacity-60", "Use FaceID/TouchID for quick access" }
                        }
                        input {
                            r#type: "checkbox",
                            class: "toggle toggle-primary",
                            checked: draft.read().bio_enabled,
                            oninput: {
                                let name = username.clone();
                                let pin = stored_pin_val;
                                move |ev| {
                                    let checked = ev.checked();
                                    draft.write().bio_enabled = checked;
                                    let name = name.clone();
                                    let pin = pin.clone();
                                    async move {
                                        user::update_security(&name, &pin, checked).await?;
                                        USER.with_mut(|u| {
                                            if let Some(u) = u.as_mut() {
                                                u.set_biometrics_enabled(checked);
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

            // Password management (Always show)
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "p-4 pb-0 text-xs opacity-60 tracking-wide", "Account Password" }
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow gap-2 text-sm",
                        div { class: "w-full",
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    placeholder: "Current Password",
                                    required: true,
                                    value: draft.read().cur_pw.clone(),
                                    oninput: move |ev| {
                                        draft.write().cur_pw = ev.value();
                                        draft.write().pw_saved = false;
                                    }
                                }
                            }
                            p { class: "validator-hint", "Required" }
                        }
                        div { class: "w-full",
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    placeholder: "New Password",
                                    required: true,
                                    minlength: 8,
                                    pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                                    value: draft.read().new_pw.clone(),
                                    oninput: move |ev| draft.write().new_pw = ev.value()
                                }
                            }
                            p { class: "validator-hint", "8+ chars, with digit, lower, upper & special" }
                        }
                        {
                            let d = draft.read();
                            let passwords_match = !d.confirm_pw.is_empty() && d.confirm_pw != d.new_pw;
                            rsx! {
                                div { class: "w-full",
                                    label {
                                        class: "input validator w-full",
                                        class: if passwords_match { "validator-error" },
                                        input {
                                            r#type: "password",
                                            placeholder: "Confirm Password",
                                            required: true,
                                            value: d.confirm_pw.clone(),
                                            oninput: move |ev| {
                                                draft.write().confirm_pw = ev.value();
                                                let val = ev.value();
                                                let name = username.clone();
                                                async move {
                                                    let (cur, new_v) = {
                                                        let d = draft.read();
                                                        (d.cur_pw.clone(), d.new_pw.clone())
                                                    };
                                                    if !cur.is_empty() && validate_password(&new_v) && val == new_v {
                                                        user::change_password(&name, &cur, &new_v).await?;
                                                        let mut d = draft.write();
                                                        d.cur_pw.clear();
                                                        d.new_pw.clear();
                                                        d.confirm_pw.clear();
                                                        d.pw_saved = true;
                                                        d.pw_error = None;
                                                    }
                                                    Ok(())
                                                }
                                            }
                                        }
                                    }
                                    p { class: "validator-hint",
                                        if passwords_match {
                                            "Passwords do not match"
                                        } else {
                                            "Required"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if draft.read().pw_saved {
                    li { class: "p-4 pt-0 text-success text-xs text-center", "Password updated ✓" }
                }
                if let Some(ref err) = draft.read().pw_error {
                    li { class: "p-4 pt-0", div { class: "text-error text-xs text-center", "{err}" } }
                }
            }
        }
    }
}
