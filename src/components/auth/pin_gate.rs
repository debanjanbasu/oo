//! PIN verification gate. Shown after successful credential check when
//! biometric authentication is unavailable or not enabled.
//!
//! Brute-force tracking is delegated to [`user::verify_pin`] which persists
//! both failed-attempt counts and cooldown timing, so remounts/restarts cannot
//! bypass lockout.

use crate::{
    components::shared::CenteredPage,
    config,
    helpers::{async_utils::now_epoch_secs, hooks::use_countdown, spawn},
    session::{
        epoch as session,
        phase::{SESSION, abandon_second_factor},
    },
    storage::background_errors::report_nonfatal,
    user::{
        self, User,
        crypto::finalize_admission,
        password::{PinStatus, PinVerifyResult, pin_status},
        store,
    },
};
use dioxus::{logger::tracing::warn, prelude::*};

fn cooldown_remaining(until: u64) -> u64 {
    until.saturating_sub(now_epoch_secs())
}

fn pending_user_matches(expected: &str) -> bool {
    SESSION
        .peek()
        .pending_user()
        .is_some_and(|user| user.username() == expected)
}

async fn wipe_pending_session() {
    if let Err(e) = store::clear_last_active().await {
        report_nonfatal(
            "auth.pin_gate",
            "Failed to clear last-active during PIN wipe",
            e,
        );
    }
    abandon_second_factor();
}

/// Prompts the user for their PIN before granting full access.
#[component]
pub fn PinGate() -> Element {
    let mut pin = use_signal(String::new);
    let mut error = use_signal(|| false);
    let mut internal_error = use_signal(|| None::<String>);
    let mut attempts = use_signal(|| 0u32);
    let mut lock_remaining = use_countdown(0);
    let mut verifying = use_signal(|| false);

    let pending_username = use_memo(|| SESSION.read().pending_user().map(User::username_arc));
    let username = pending_username().map_or_else(String::new, |name| name.to_string());

    use_effect(move || {
        let Some(name) = pending_username() else {
            return;
        };
        let epoch = session::current_epoch();
        spawn(async move {
            let status = pin_status(name.as_ref()).await;
            if !session::is_current(epoch) || !pending_user_matches(name.as_ref()) {
                return;
            }
            match status {
                Ok(PinStatus::Ready { attempts: count }) => {
                    attempts.set(count);
                    error.set(false);
                    internal_error.set(None);
                    lock_remaining.set(0);
                }
                Ok(PinStatus::Cooldown {
                    attempts: count,
                    until,
                }) => {
                    attempts.set(count);
                    error.set(false);
                    internal_error.set(None);
                    pin.set(String::new());
                    lock_remaining.set(cooldown_remaining(until));
                }
                Ok(PinStatus::Exhausted) => {
                    warn!(
                        "PIN attempts already exhausted for pending session {}",
                        name.as_ref()
                    );
                    wipe_pending_session().await;
                }
                Err(e) => {
                    warn!(
                        "Failed to load PIN attempt state for {}: {e:#}",
                        name.as_ref()
                    );
                    internal_error.set(Some(
                        "Unable to verify PIN right now. Please try again.".to_string(),
                    ));
                    lock_remaining.set(0);
                }
            }
        });
    });

    let should_verify = use_memo(move || {
        let attempt = pin();
        attempt.len() >= config::validation::PIN_MIN_LEN && lock_remaining() == 0
    });

    use_effect(move || {
        if !should_verify() || verifying() {
            return;
        }
        let Some(pending) = SESSION.peek().pending_user().cloned() else {
            return;
        };
        let name = pending.username().to_string();
        let epoch = session::current_epoch();
        let attempt = pin();
        error.set(false);
        internal_error.set(None);
        verifying.set(true);
        spawn(async move {
            let result = user::verify_pin(&name, &attempt).await;
            verifying.set(false);
            if !session::is_current(epoch)
                || pin.peek().as_str() != attempt
                || !pending_user_matches(&name)
            {
                return;
            }
            match result {
                Ok(PinVerifyResult::Verified) => {
                    finalize_admission(pending).await;
                }
                Ok(PinVerifyResult::Incorrect { attempts: count }) => {
                    attempts.set(count);
                    error.set(true);
                    pin.set(String::new());
                }
                Ok(PinVerifyResult::Cooldown {
                    attempts: count,
                    until,
                }) => {
                    attempts.set(count);
                    error.set(false);
                    pin.set(String::new());
                    lock_remaining.set(cooldown_remaining(until));
                }
                Ok(PinVerifyResult::Exhausted) => {
                    attempts.set(config::pin_gate::MAX_PIN_ATTEMPTS);
                    warn!("PIN attempts exhausted for pending session {name}");
                    wipe_pending_session().await;
                }
                Err(e) => {
                    warn!("Failed to verify PIN for {name}: {e:#}");
                    error.set(false);
                    pin.set(String::new());
                    internal_error.set(Some(
                        "Unable to verify PIN right now. Please try again.".to_string(),
                    ));
                }
            }
        });
    });

    let remaining = lock_remaining();
    let is_locked = remaining > 0;
    let current_attempts = attempts();

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-xs gap-2",
                p { class: "text-center mb-2", "{username}" }
                div {
                    label {
                        class: "input input-sm validator w-full",
                        class: if error() { "validator-error" },
                        span {
                            class: "icon-[line-md--hash-small]",
                            "aria-hidden": "true",
                        }
                        input {
                            r#type: "password",
                            inputmode: "numeric",
                            "aria-label": "PIN",
                            placeholder: "PIN",
                            value: pin,
                            required: true,
                            disabled: is_locked,
                            pattern: "[0-9]{{6,}}",
                            autofocus: true,
                            oninput: move |ev| {
                                error.set(false);
                                internal_error.set(None);
                                pin.set(ev.value());
                            },
                        }
                    }
                    p { class: "validator-hint",
                        if let Some(err) = internal_error() {
                            span { class: "text-error", "{err}" }
                        } else if is_locked {
                            "Too many attempts. Try again in {remaining}s"
                        } else if error() {
                            "Incorrect PIN"
                        } else {
                            "6 or more digits"
                        }
                    }
                }
                if (config::pin_gate::LOCKOUT_THRESHOLD..config::pin_gate::WIPE_THRESHOLD).contains(&current_attempts) {
                    p { class: "text-warning text-center mt-1",
                        "{config::pin_gate::WIPE_THRESHOLD - current_attempts} attempts remaining before session wipe"
                    }
                }
                button {
                    class: "btn btn-sm btn-ghost btn-block",
                    onclick: move |_| {
                        abandon_second_factor();
                    },
                    "Use a different account"
                }
            }
        }
    }
}
