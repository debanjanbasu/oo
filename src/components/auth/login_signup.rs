//! Login and signup page. Uses a reactive auto-login pattern: credential
//! validation triggers automatically whenever the username/password signals change.

use std::borrow::Cow;
use crate::{
    components::shared::{CenteredPage, OrDividerLink},
    helpers::{
        async_utils::sleep_ms,
        auth::admit_user,
        login_signup::{validate_password, validate_username},
    },
    models::user::{self, CredentialCheck},
};
use dioxus::prelude::*;

/// Result of a credential check against the local Veilid store.
#[derive(Clone, Debug, PartialEq, Eq)]
enum AuthStatus {
    /// Username not found in the local store.
    NotFound,
    /// Password did not match (keypair decryption failed).
    Incorrect,
    /// Unexpected error during authentication.
    Error(Cow<'static, str>),
}

/// Combined login / signup form.
///
/// As the user types, a `use_effect` reactively calls `check_credentials`.
/// If the user is not found, a "create" button appears to register locally.
#[component]
pub fn LoginSignup() -> Element {
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut remember_me = use_signal(|| true);
    let mut status = use_signal(|| None::<AuthStatus>);
    let mut submitting = use_signal(|| false);
    let mut signup_error = use_signal(|| None::<String>);
    let mut auth_generation = use_signal(|| 0u64);
    let mut is_checking = use_signal(|| false);
    let mut last_auth_attempt = use_signal(|| None::<(String, String, bool)>);

    let is_valid = use_memo(move || {
        validate_username(&username.read()) && validate_password(&password.read())
    });
    let show_create = use_memo(move || matches!(*status.read(), Some(AuthStatus::NotFound)));

    // Reactive auto-login: whenever username or password changes (and both are
    // valid), spawn a credential check. Stale results are discarded by comparing
    // current signal values against the captured snapshot.
    use_effect(move || {
        if !is_valid() || submitting() {
            status.set(None);
            is_checking.set(false);
            last_auth_attempt.set(None);
            return;
        }
        let u = username();
        let p = password();
        let remember = remember_me();
        let attempt = (u.clone(), p.clone(), remember);
        if is_checking() || last_auth_attempt.read().as_ref() == Some(&attempt) {
            return;
        }
        auth_generation.set(auth_generation().wrapping_add(1));
        let generation = auth_generation();
        last_auth_attempt.set(Some(attempt));
        status.set(None);
        spawn(async move {
            sleep_ms(250).await;
            if auth_generation() != generation {
                return;
            }
            if username.peek().as_str() != u || password.peek().as_str() != p || *remember_me.peek() != remember {
                return;
            }
            is_checking.set(true);
            match user::check_credentials(&u, &p, remember).await {
                Ok((CredentialCheck::Success, Some(user))) => {
                    admit_user(user).await;
                }
                Ok((CredentialCheck::NotFound, _)) => {
                    status.set(Some(AuthStatus::NotFound));
                }
                Ok((CredentialCheck::Incorrect, _)) => {
                    status.set(Some(AuthStatus::Incorrect));
                }
                Ok((CredentialCheck::Success, None)) => {
                    status.set(Some(AuthStatus::Error("internal auth state".into())));
                }
                Err(err) => {
                    status.set(Some(AuthStatus::Error(err.to_string().into())));
                }
            }
            if auth_generation() == generation {
                is_checking.set(false);
            }
        });
    });

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-md gap-2 text-xs",
                div {
                    input {
                        r#type: "text",
                        class: "input input-sm validator w-full",
                        value: username,
                        name: "username",
                        autocomplete: "username",
                        placeholder: "Username",
                        required: true,
                        minlength: 3,
                        maxlength: 256,
                        oninput: move |ev| username.set(ev.value()),
                    }
                    p { class: "validator-hint", "3-256 characters" }
                }
                div { class: "join w-full",
                    div { class: "join-item grow relative",
                        input {
                            r#type: "password",
                            class: "input input-sm validator join-item w-full",
                            value: password,
                            name: "password",
                            autocomplete: "current-password",
                            placeholder: "Password",
                            required: true,
                            minlength: 8,
                            maxlength: 256,
                            pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                            oninput: move |ev| password.set(ev.value()),
                        }
                        p { class: "validator-hint",
                            "8-256 chars, with digit, lower, upper & special"
                        }
                    }
                    if show_create() {
button {
class: "btn btn-secondary btn-sm btn-square join-item",
                            "aria-label": "Create local user",
                            disabled: submitting(),
                            onclick: move |_| {
                                let u = username();
                                let p = password();
                                let remember = remember_me();
                                async move {
                                    submitting.set(true);
                                    signup_error.set(None);
                                    match user::signup(&u, &p, remember).await {
                                        Ok(user) => admit_user(user).await,
                                        Err(e) => {
                                            submitting.set(false);
                                            signup_error.set(Some(e.to_string()));
                                            return;
                                        }
                                    }
                                    submitting.set(false);
                                }
                            },
                            span {
                                class: "icon-[line-md--person-add-twotone]",
                                "aria-hidden": "true",
                            }
                        }
                    }
                }
                if is_valid() {
                    label { class: "label cursor-pointer gap-4 justify-center my-4",
                        input {
                            r#type: "checkbox",
                            class: "checkbox checkbox-sm checkbox-primary",
                            checked: remember_me,
                            "aria-label": "Remember on this device",
                            oninput: move |ev| remember_me.set(ev.checked()),
                        }
                        "Remember on this device"
                    }
                }
            div { class: "text-center", "aria-live": "polite",
                if is_checking() {
                    p { class: "text-base-content/60", "Checking credentials..." }
                }
                match &*status.read() {
                    None => rsx! {},
                    Some(AuthStatus::NotFound) => rsx! { "No local user found. You should create one." },
                    Some(AuthStatus::Incorrect) => rsx! { "Credentials don't match." },
                    Some(AuthStatus::Error(err)) => rsx! {
                        span { class: "text-error", "{err}" }
                    },
                }
                if let Some(ref err) = *signup_error.read() {
                    p { class: "text-error mt-1", "{err}" }
                }
            }
                OrDividerLink {
                    href: "/pair",
                    label: "Pair from another device",
                    icon_class: "icon-[line-md--link-twotone]",
                }
            }
        }
    }
}

/// Catch-all route handler: renders `LoginSignup` for any unrecognised path.
#[component]
pub fn LoginSignupCatchAll(route: Vec<String>) -> Element {
    rsx! {
        LoginSignup {}
    }
}
