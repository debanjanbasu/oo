//! Login and signup page. Uses a reactive auto-login pattern: credential
//! validation triggers automatically whenever the username/password signals change.

use crate::{
    USER,
    helpers::login_signup::{validate_password, validate_username},
    models::user::{self, CredentialCheck},
    router::{OnboardingRoute, Route},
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
    Error(String),
}

/// Combined login / signup form.
///
/// As the user types, a `use_effect` reactively calls `check_credentials`.
/// If the user is not found, a "create" button appears to register locally.
#[component]
pub fn LoginSignup() -> Element {
    let nav = use_navigator();
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut remember_me = use_signal(|| true);
    let mut status = use_signal(|| None::<AuthStatus>);

    // Redirect away if the user is already authenticated (e.g. browser back-nav).
    use_effect(move || {
        if let Some(ref user) = *USER.read() {
            if user.needs_onboarding() {
                let _ = nav.replace(OnboardingRoute::PostRegister);
            } else {
                let _ = nav.replace(Route::default());
            }
        }
    });

    let is_valid = use_memo(move || {
        validate_username(&username.read()) && validate_password(&password.read())
    });
    let show_create = use_memo(move || matches!(*status.read(), Some(AuthStatus::NotFound)));

    // Reactive auto-login: whenever username or password changes (and both are
    // valid), spawn a credential check. Stale results are discarded by comparing
    // current signal values against the captured snapshot.
    use_effect(move || {
        if !is_valid() {
            status.set(None);
            return;
        }
        let u = username();
        let p = password();
        let remember = *remember_me.peek();
        status.set(None);
        spawn(async move {
            // Skip if signals changed while this task was queued.
            if username.peek().as_str() != u || password.peek().as_str() != p {
                return;
            }
            match user::check_credentials(&u, &p, remember).await {
                Ok((CredentialCheck::Success, Some(user))) => {
                    let needs_onboarding = user.needs_onboarding();
                    USER.with_mut(|state| *state = Some(user));
                    if needs_onboarding {
                        let _ = nav.replace(OnboardingRoute::PostRegister);
                    } else {
                        let _ = nav.replace(Route::default());
                    }
                }
                Ok((CredentialCheck::NotFound, _)) => {
                    status.set(Some(AuthStatus::NotFound));
                }
                Ok((CredentialCheck::Incorrect, _)) => {
                    status.set(Some(AuthStatus::Incorrect));
                }
                Ok((CredentialCheck::Success, None)) => {
                    status.set(Some(AuthStatus::Error("internal auth state".to_string())));
                }
                Err(err) => {
                    status.set(Some(AuthStatus::Error(err.to_string())));
                }
            }
        });
    });

    rsx! {
        div { class: "grid min-h-dvh place-items-center p-4",
            fieldset { class: "fieldset w-full max-w-xs gap-2",
                div {
                    label { class: "input validator",
                        span {
                            class: "icon-[line-md--person-twotone] opacity-70",
                            "aria-hidden": "true",
                        }
                        input {
                            r#type: "text",
                            value: username,
                            name: "username",
                            autocomplete: "username",
                            placeholder: "Username",
                            required: true,
                            minlength: 3,
                            maxlength: 256,
                            oninput: move | ev
                                                                                                                                                                                                                                                                                                                                                                                    | username.set(ev.value()),
                        }
                    }
                    p { class: "validator-hint", "3-256 characters" }
                }
                div { class: "join w-full",
                    label { class: "input validator join-item grow",
                        span {
                            class: "icon-[line-md--security-twotone] opacity-70",
                            "aria-hidden": "true",
                        }
                        input {
                            r#type: "password",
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
                    }
                    if show_create() {
                        button {
                            class: "btn btn-secondary btn-square join-item",
                            "aria-label": "Create local user",
                            onclick: move |_| {
                                let u = username();
                                let p = password();
                                let remember = remember_me();
                                async move {
                                    let user = user::signup(&u, &p, remember).await?;
                                    let needs_onboarding = user.needs_onboarding();
                                    USER.with_mut(|state| *state = Some(user));
                                    if needs_onboarding {
                                        let _ = nav.replace(OnboardingRoute::PostRegister);
                                    } else {
                                        let _ = nav.replace(Route::default());
                                    }
                                    Ok(())
                                }
                            },
                            span {
                                class: "icon-[line-md--account-add] size-5",
                                "aria-hidden": "true",
                            }
                        }
                    }
                }
                p { class: "validator-hint",
                    "8-256 characters, including 0-9, a-z, A-Z, & [!@#$%^&*()_+-]"
                }
                if is_valid() {
                    label { class: "flex items-center gap-4 cursor-pointer justify-center text-sm my-2",
                        input {
                            r#type: "checkbox",
                            class: "checkbox checkbox-primary",
                            checked: remember_me,
                            "aria-label": "Remember on this device",
                            oninput: move |ev| remember_me.set(ev.checked()),
                        }
                        "Remember on this device"
                    }
                }
                div {
                    class: "text-sm opacity-80 min-h-5 text-center",
                    "aria-live": "polite",
                    match &*status.read() {
                        None => rsx! {
                            span { "" }
                        },
                        Some(AuthStatus::NotFound) => rsx! {
                            span { "No local user found. You should create one." }
                        },
                        Some(AuthStatus::Incorrect) => rsx! {
                            span { "Credentials don't match." }
                        },
                        Some(AuthStatus::Error(err)) => rsx! {
                            span { class: "text-error", "{err}" }
                        },
                    }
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
