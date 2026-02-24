//! Security settings page — PIN change, password change, and biometrics toggle.
//! Each section auto-saves when the confirm field matches and all validations pass.

use crate::{
    helpers::{biometric, login_signup::validate_password, post_register::validate_pin},
    models::user,
    USER,
};
use dioxus::prelude::*;

/// Security settings: change PIN, change password, toggle biometrics.
#[component]
pub fn Security() -> Element {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return rsx! {};
    };
    let username = user.username().to_string();
    let mut current_pin = use_signal(String::new);
    let mut new_pin = use_signal(String::new);
    let mut confirm_pin = use_signal(String::new);
    let mut biometrics = use_signal(|| user.biometrics_enabled());
    let mut stored_pin = use_signal(|| user.pin().to_string());
    drop(user_guard);

    let current_pin_ok = use_memo(move || *current_pin.read() == *stored_pin.read());
    let new_pin_ok = use_memo(move || validate_pin(&new_pin.read()));
    let pin_match = use_memo(move || {
        !confirm_pin.read().is_empty() && *new_pin.read() == *confirm_pin.read()
    });
    let mut pin_error = use_signal(|| None::<String>);
    let mut pin_saved = use_signal(|| false);

    // ── Password state ──
    let mut cur_pw = use_signal(String::new);
    let mut new_pw = use_signal(String::new);
    let mut confirm_pw = use_signal(String::new);
    let mut pw_error = use_signal(|| None::<String>);
    let mut pw_saved = use_signal(|| false);
    let new_pw_ok = use_memo(move || validate_password(&new_pw.read()));
    let pw_match = use_memo(move || {
        !confirm_pw.read().is_empty() && *new_pw.read() == *confirm_pw.read()
    });

    let pin_uname = username.clone();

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
                                    oninput: move |ev| {
                                        current_pin.set(ev.value());
                                        pin_saved.set(false);
                                    },
                                }
                            }
                            p { class: "validator-hint",
                                if !current_pin.read().is_empty() && !current_pin_ok() {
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
                                if !new_pin.read().is_empty() && !new_pin_ok() {
                                    "6 or more digits"
                                }
                            }
                        }
                        div {
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    inputmode: "numeric",
                                    placeholder: "Confirm New PIN",
                                    value: confirm_pin,
                                    required: true,
                                    pattern: "[0-9]{{6,}}",
                                    oninput: move |ev| {
                                        confirm_pin.set(ev.value());
                                        let val = ev.value();
                                        let uname = pin_uname.clone();
                                        async move {
                                            if *current_pin.read() == *stored_pin.read()
                                                && validate_pin(&new_pin.read())
                                                && val == *new_pin.read()
                                            {
                                                let pin_val = new_pin();
                                                let bio = biometrics();
                                                match user::update_security(&uname, &pin_val, bio)
                                                    .await
                                                {
                                                    Ok(()) => {
                                                        USER.with_mut(|u| {
                                                            if let Some(u) = u.as_mut() {
                                                                u.set_pin(&pin_val);
                                                                u.set_biometrics_enabled(bio);
                                                            }
                                                        });
                                                        stored_pin.set(pin_val);
                                                        current_pin.set(String::new());
                                                        new_pin.set(String::new());
                                                        confirm_pin.set(String::new());
                                                        pin_error.set(None);
                                                        pin_saved.set(true);
                                                    }
                                                    Err(err) => {
                                                        pin_error.set(Some(err.to_string()));
                                                    }
                                                }
                                            }
                                        }
                                    },
                                }
                            }
                            p { class: "validator-hint",
                                if !confirm_pin.read().is_empty() && !pin_match() {
                                    span { class: "text-error", "PINs don't match" }
                                }
                            }
                        }
                    }
                }
            }

            if pin_saved() {
                div { class: "text-success text-sm text-center", "PIN updated ✓" }
            }
            if let Some(err) = pin_error.read().as_ref() {
                div { class: "text-error text-sm text-center", "{err}" }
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

            // ── Change Password ──
            ul { class: "list bg-base-100 rounded-box shadow-md",
                li { class: "p-4 pb-0 text-xs opacity-60 tracking-wide", "Change Password" }
                li { class: "list-row",
                    fieldset { class: "fieldset list-col-grow gap-2 text-sm",
                        label { class: "input validator w-full",
                            input {
                                r#type: "password",
                                placeholder: "Current Password",
                                value: cur_pw,
                                required: true,
                                oninput: move |ev| {
                                    cur_pw.set(ev.value());
                                    pw_error.set(None);
                                    pw_saved.set(false);
                                },
                            }
                        }
                        div {
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    placeholder: "New Password",
                                    value: new_pw,
                                    required: true,
                                    minlength: 8,
                                    maxlength: 256,
                                    pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                                    oninput: move |ev| new_pw.set(ev.value()),
                                }
                            }
                            p { class: "validator-hint",
                                if !new_pw.read().is_empty() && !new_pw_ok() {
                                    "8+ chars, with digit, lower, upper & special"
                                }
                            }
                        }
                        div {
                            label { class: "input validator w-full",
                                input {
                                    r#type: "password",
                                    placeholder: "Confirm New Password",
                                    value: confirm_pw,
                                    required: true,
                                    oninput: move |ev| {
                                        confirm_pw.set(ev.value());
                                        let val = ev.value();
                                        let uname = username.clone();
                                        async move {
                                            let cur = cur_pw();
                                            let new_val = new_pw();
                                            if !cur.is_empty()
                                                && validate_password(&new_val)
                                                && val == new_val
                                            {
                                                match user::change_password(&uname, &cur, &new_val)
                                                    .await
                                                {
                                                    Ok(()) => {
                                                        cur_pw.set(String::new());
                                                        new_pw.set(String::new());
                                                        confirm_pw.set(String::new());
                                                        pw_error.set(None);
                                                        pw_saved.set(true);
                                                    }
                                                    Err(err) => {
                                                        pw_error.set(Some(err.to_string()));
                                                    }
                                                }
                                            }
                                        }
                                    },
                                }
                            }
                            p { class: "validator-hint",
                                if !confirm_pw.read().is_empty() && !pw_match() {
                                    span { class: "text-error", "Passwords don't match" }
                                }
                            }
                        }
                    }
                }
            }

            if pw_saved() {
                div { class: "text-success text-sm text-center", "Password updated ✓" }
            }
            if let Some(err) = pw_error.read().as_ref() {
                div { class: "text-error text-sm text-center", "{err}" }
            }
        }
    }
}
