//! Login and signup page. Uses a reactive auto-login pattern: credential
//! validation triggers automatically whenever the username/password signals change.

use crate::{
    components::shared::{CenteredPage, OrDividerLink},
    session::phase::{SESSION, SessionPhase},
    storage::background_errors::report_nonfatal,
    user::{
        self, AuthOutcome, clear_pending_admission_effects,
        crypto::admit_user,
        stage_local_auth,
        validation::{validate_password, validate_username},
    },
};
use dioxus::{dioxus_core::Task, prelude::*};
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

fn should_skip_auth_attempt(
    last_attempt: Option<&AuthAttempt>,
    current_attempt: &AuthAttempt,
) -> bool {
    last_attempt == Some(current_attempt)
}

fn auth_attempt_matches_current(
    attempt: &AuthAttempt,
    username: &str,
    password: &str,
    remember_me: bool,
) -> bool {
    attempt.0 == username && attempt.1 == password && attempt.2 == remember_me
}

fn cancel_task(mut task: Signal<Option<Task>>) {
    if let Some(active_task) = task() {
        active_task.cancel();
        task.set(None);
    }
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
    let mut auth_generation = use_signal(|| 0_u64);
    let mut signup_generation = use_signal(|| 0_u64);
    let mut last_auth_attempt = use_signal(|| None::<AuthAttempt>);
    let mut auth_task = use_signal(|| None::<Task>);
    let mut signup_task = use_signal(|| None::<Task>);

    let is_valid = use_memo(move || {
        validate_username(&username.read()) && validate_password(&password.read())
    });
    let show_create = use_memo(move || matches!(*status.read(), Some(AuthStatus::NotFound)));

    // Reactive auto-login: whenever username or password changes (and both are
    // valid), spawn a credential check. Superseded auth/signup tasks are
    // actively cancelled on input changes, any staged post-admission effects
    // are cleared before a new attempt can win, and completed results are still
    // discarded by comparing the current signals against the captured snapshot
    // before mutating auth state.
    use_effect(move || {
        if matches!(*SESSION.read(), SessionPhase::Authenticated(_)) {
            auth_generation.with_mut(|current| *current = current.wrapping_add(1));
            cancel_task(auth_task);
            cancel_task(signup_task);
            last_auth_attempt.set(None);
            return;
        }
        if !is_valid() || submitting() {
            auth_generation.with_mut(|current| *current = current.wrapping_add(1));
            cancel_task(auth_task);
            clear_pending_admission_effects();
            status.set(None);
            last_auth_attempt.set(None);
            return;
        }
        let attempt = (username(), password(), remember_me());
        if should_skip_auth_attempt(last_auth_attempt.read().as_ref(), &attempt) {
            return;
        }
        auth_generation.with_mut(|current| *current = current.wrapping_add(1));
        let generation = auth_generation();
        let username_snapshot = attempt.0.clone();
        let password_snapshot = attempt.1.clone();
        let remember_snapshot = attempt.2;
        last_auth_attempt.set(Some(attempt.clone()));
        status.set(None);
        cancel_task(auth_task);
        auth_task.set(Some(spawn(async move {
            let is_current = || {
                auth_generation() == generation
                    && auth_attempt_matches_current(
                        &attempt,
                        username.peek().as_str(),
                        password.peek().as_str(),
                        *remember_me.peek(),
                    )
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
            auth_task.set(None);
        })));
    });

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-xs gap-2",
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
                        oninput: move |ev| {
                            cancel_task(auth_task);
                            cancel_task(signup_task);
                            clear_pending_admission_effects();
                            signup_generation.with_mut(|current| *current = current.wrapping_add(1));
                            submitting.set(false);
                            signup_error.set(None);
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
                            value: password,
                            name: "password",
                            autocomplete: "current-password",
                            placeholder: "Password",
                            required: true,
                            minlength: 8,
                            maxlength: 256,
                            pattern: r"(?=.*[0-9])(?=.*[a-z])(?=.*[A-Z])(?=.*[!@#$%\^&\*\(\)_\+\-]).{{8,256}}",
                            oninput: move |ev| {
                                cancel_task(auth_task);
                                cancel_task(signup_task);
                                clear_pending_admission_effects();
                                signup_generation.with_mut(|current| *current = current.wrapping_add(1));
                                submitting.set(false);
                                signup_error.set(None);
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
                            "aria-label": "Create local user",
                            disabled: submitting(),
                            onclick: move |_| {
                                let attempt = (username(), password(), remember_me());
                                let generation = {
                                    signup_generation.with_mut(|current| *current = current.wrapping_add(1));
                                    signup_generation()
                                };
                                let username_snapshot = attempt.0.clone();
                                let password_snapshot = attempt.1.clone();
                                let remember_snapshot = attempt.2;
                                cancel_task(auth_task);
                                cancel_task(signup_task);
                                clear_pending_admission_effects();
                                submitting.set(true);
                                signup_error.set(None);
                                signup_task.set(Some(spawn(async move {
                                    let is_current = || {
                                        signup_generation() == generation
                                            && auth_attempt_matches_current(
                                                &attempt,
                                                username.peek().as_str(),
                                                password.peek().as_str(),
                                                *remember_me.peek(),
                                            )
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
                                            submitting.set(false);
                                            admit_user(user).await;
                                        }
                                        Err(err) => {
                                            report_nonfatal(
                                                "auth.login_signup",
                                                "Signup failed",
                                                format!("{username_snapshot}: {err}"),
                                            );
                                            if is_current() {
                                                submitting.set(false);
                                                signup_error.set(Some(
                                                    "Unable to create account right now. Please try again."
                                                        .to_string(),
                                                ));
                                            }
                                        }
                                    }
                                    signup_task.set(None);
                                })));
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
                            checked: remember_me,
                            "aria-label": "Remember on this device",
                            oninput: move |ev| {
                                cancel_task(auth_task);
                                cancel_task(signup_task);
                                clear_pending_admission_effects();
                                signup_generation.with_mut(|current| *current = current.wrapping_add(1));
                                submitting.set(false);
                                signup_error.set(None);
                                remember_me.set(ev.checked());
                            },
                        }
                        "Remember on this device"
                    }
                }
                div { class: "text-center", "aria-live": "polite",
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
