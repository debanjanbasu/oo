//! Login and signup page. Uses a reactive auto-login pattern: credential
//! validation triggers automatically whenever the username/password signals change.

use crate::components::auth::{LatestAttemptController, use_latest_attempt_controller};
use crate::{
    components::{
        auth::pin_gate::PIN_WIPE_FLASH,
        shared::{CenteredPage, OrDividerLink},
    },
    platform::deep_link,
    router::AuthRoute,
    session::phase::{SESSION, SessionPhase},
    storage::background_errors::report_nonfatal,
    user::{
        self, AuthOutcome, clear_pending_admission_effects,
        crypto::admit_user,
        stage_local_auth,
        validation::{validate_password, validate_username},
    },
};
use dioxus::prelude::*;
use std::borrow::Cow;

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

type AuthAttempt = (String, String, bool);

fn reset_signup_state(
    auth_attempt: LatestAttemptController,
    signup_attempt: LatestAttemptController,
    mut signup_error: Signal<Option<String>>,
) {
    auth_attempt.cancel();
    if signup_attempt.is_busy() {
        signup_attempt.reset(clear_pending_admission_effects);
    }
    if signup_error.peek().is_some() {
        signup_error.set(None);
    }
}

/// Combined login / signup form.
///
/// As the user types, a `use_effect` reactively calls `check_credentials`.
/// If the user is not found, a "create" button appears to register locally.
#[component]
pub fn LoginSignup() -> Element {
    let nav = use_navigator();
    let refresh_signal = deep_link::use_runtime_refresh_signal();
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut remember_me = use_signal(|| true);
    let mut status = use_signal(|| None::<AuthStatus>);
    let mut signup_error = use_signal(|| None::<String>);
    let mut last_auth_attempt = use_signal(|| None::<AuthAttempt>);
    let auth_attempt = use_latest_attempt_controller();
    let signup_attempt = use_latest_attempt_controller();

    // Consume one-shot flash from PIN exhaustion wipe.
    let pin_wipe_notice = use_signal(|| {
        if *PIN_WIPE_FLASH.peek() {
            *PIN_WIPE_FLASH.write() = false;
            true
        } else {
            false
        }
    });

    let is_valid = use_memo(move || {
        validate_username(&username.read()) && validate_password(&password.read())
    });
    let show_create = use_memo(move || matches!(*status.read(), Some(AuthStatus::NotFound)));

    use_effect(move || {
        let _ = refresh_signal();
        if deep_link::pending_route() == Some(deep_link::DeepLinkRoute::Pairing) {
            nav.replace(AuthRoute::Pairing);
        }
    });

    // Reactive auto-login: whenever username or password changes (and both are
    // valid), spawn a credential check. Superseded auth/signup tasks are
    // actively cancelled on input changes, any staged post-admission effects
    // are cleared before a new attempt can win, and completed results are still
    // discarded by comparing the current signals against the captured snapshot
    // before mutating auth state.
    use_effect(move || {
        if matches!(*SESSION.read(), SessionPhase::Authenticated(_)) {
            if auth_attempt.is_busy() {
                auth_attempt.cancel();
            }
            if signup_attempt.is_busy() {
                signup_attempt.cancel();
            }
            if last_auth_attempt.peek().is_some() {
                last_auth_attempt.set(None);
            }
            return;
        }
        if !is_valid() || signup_attempt.is_busy() {
            if auth_attempt.is_busy() {
                auth_attempt.reset(clear_pending_admission_effects);
            }
            if status.peek().is_some() {
                status.set(None);
            }
            if last_auth_attempt.peek().is_some() {
                last_auth_attempt.set(None);
            }
            return;
        }
        let attempt = (username(), password(), remember_me());
        if last_auth_attempt.read().as_ref() == Some(&attempt) {
            return;
        }
        let attempt_id = auth_attempt.begin();
        let username_snapshot = attempt.0.clone();
        let password_snapshot = attempt.1.clone();
        let remember_snapshot = attempt.2;
        last_auth_attempt.set(Some(attempt.clone()));
        if status.peek().is_some() {
            status.set(None);
        }
        auth_attempt.replace_task(spawn(async move {
            let is_current = || {
                auth_attempt.is_current(attempt_id)
                    && attempt.0 == username.peek().as_str()
                    && attempt.1 == password.peek().as_str()
                    && attempt.2 == *remember_me.peek()
                    && !matches!(*SESSION.peek(), SessionPhase::Authenticated(_))
            };
            let result = user::check_credentials(&username_snapshot, &password_snapshot).await;
            if !is_current() {
                return;
            }
            match result {
                Ok(AuthOutcome::Authenticated(user)) => {
                    let mut user = *user;
                    stage_local_auth(&mut user, &password_snapshot, remember_snapshot).await;
                    if !is_current() {
                        clear_pending_admission_effects();
                        return;
                    }
                    admit_user(user).await;
                }
                Ok(AuthOutcome::NotFound) => {
                    status.set(Some(AuthStatus::NotFound));
                }
                Ok(AuthOutcome::Incorrect) => {
                    status.set(Some(AuthStatus::Incorrect));
                }
                Err(err) => {
                    report_nonfatal("auth.login_signup", "Credential check failed", &err);
                    status.set(Some(AuthStatus::Error(
                        "Unable to check credentials right now. Please try again.".into(),
                    )));
                }
            }
            auth_attempt.finish(attempt_id);
        }));
    });

    rsx! {
        CenteredPage {
            fieldset {
                class: "fieldset w-full max-w-xs gap-2",
                div {
                    input {
                        r#type: "text",
                        class: "input input-sm validator w-full",
                        id: "login-username-input",
                        value: username,
                        name: "username",
                        autocomplete: "username",
                        "aria-label": "Login username",
                        placeholder: "Username",
                        required: true,
                        minlength: 3,
                        maxlength: 256,
                        oninput: move |ev| {
                            reset_signup_state(auth_attempt, signup_attempt, signup_error);
                            username.set(ev.value());
                        },
                    }
                    p { class: "validator-hint", "3-256 characters" }
                }
                div { class: "join w-full",
                    div { class: "join-item grow relative",
                        input {
                            r#type: "password",
                            class: "input input-sm validator join-item w-full",
                            id: "login-password-input",
                            value: password,
                            name: "password",
                            autocomplete: "current-password",
                            "aria-label": "Login password",
                            placeholder: "Password",
                            required: true,
                            minlength: 8,
                            maxlength: 256,
                            pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                            oninput: move |ev| {
                                reset_signup_state(auth_attempt, signup_attempt, signup_error);
                                password.set(ev.value());
                            },
                        }
                        p { class: "validator-hint",
                            "8-256 chars, with digit, lower, upper & special"
                        }
                    }
                    if show_create() {
                        button {
                            class: "btn btn-secondary btn-square btn-sm join-item",
                            id: "create-account-button",
                            "aria-label": "Create local user",
                            disabled: signup_attempt.is_busy(),
                            onclick: move |_| {
                                let attempt = (username(), password(), remember_me());
                                let username_snapshot = attempt.0.clone();
                                let password_snapshot = attempt.1.clone();
                                let remember_snapshot = attempt.2;
                                if auth_attempt.is_busy() {
                                    auth_attempt.cancel();
                                }
                                clear_pending_admission_effects();
                                if signup_error.peek().is_some() {
                                    signup_error.set(None);
                                }
                                let attempt_id = signup_attempt.begin();
                                signup_attempt.replace_task(spawn(async move {
                                    let is_current = || {
                                        signup_attempt.is_current(attempt_id)
                                            && attempt.0 == username.peek().as_str()
                                            && attempt.1 == password.peek().as_str()
                                            && attempt.2 == *remember_me.peek()
                                            && !matches!(*SESSION.peek(), SessionPhase::Authenticated(_))
                                    };
                                    match user::signup(&username_snapshot, &password_snapshot).await {
                                        Ok(user) => {
                                            if !is_current() {
                                                return;
                                            }
                                            let mut user = user;
                                            stage_local_auth(
                                                &mut user,
                                                &password_snapshot,
                                                remember_snapshot,
                                            )
                                            .await;
                                            if !is_current() {
                                                clear_pending_admission_effects();
                                                return;
                                            }
                                            admit_user(user).await;
                                        }
                                        Err(err) => {
                                            report_nonfatal(
                                                "auth.login_signup",
                                                "Signup failed",
                                                format!("{username_snapshot}: {err}"),
                                            );
                                            if is_current() {
                                                signup_error.set(Some(
                                                    "Unable to create account right now. Please try again."
                                                        .to_string(),
                                                ));
                                            }
                                        }
                                    }
                                    signup_attempt.finish(attempt_id);
                                }));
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
                            class: "checkbox checkbox-xs",
                            id: "auth-remember-me-checkbox",
                            checked: remember_me,
                            "aria-label": "Remember on this device",
                            oninput: move |ev| {
                                reset_signup_state(auth_attempt, signup_attempt, signup_error);
                                remember_me.set(ev.checked());
                            },
                        }
                        "Remember on this device"
                    }
                }
                div { class: "text-center", "aria-live": "polite",
                    if pin_wipe_notice() {
                        p { class: "text-warning mb-1", "PIN attempts exhausted. Please log in again." }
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
                        p { class: "text-error mt-1", "{err.to_string()}" }
                    }
                }
                OrDividerLink {
                    href: "/pair",
                    label: "Pair from another device",
                    icon_class: "icon-[line-md--link]",
                }
            }
        }
    }
}

/// Catch-all route handler: renders `LoginSignup` for any unrecognised path.
#[component]
pub fn LoginSignupCatchAll(route: Vec<String>) -> Element {
    drop(route);
    rsx! {
        LoginSignup {}
    }
}
