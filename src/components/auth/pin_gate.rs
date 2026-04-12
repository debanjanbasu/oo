//! PIN verification gate. Shown after successful credential check when
//! biometric authentication is unavailable or not enabled.
//!
//! Includes brute-force protection with **persisted** attempt counts:
//! - After 5 failures: 30-second cooldown
//! - After 10 failures: session wiped, must re-enter password
//!
//! Attempt counts survive app restarts via `oo_session` table store.

use crate::{
    components::shared::CenteredPage,
    helpers::{
        async_utils::now_epoch_secs, hooks::use_countdown, session, session_phase::{SESSION, abandon_second_factor}, spawn,
        sync::background_errors::report_nonfatal,
    },
    user::crypto::finalize_admission,
    user::{self, store},
};
use dioxus::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PinState {
    #[default]
    Editing,
    Locked {
        until: u64,
    },
    Wiped,
}

/// Maximum failures before a cooldown is applied.
const LOCKOUT_THRESHOLD: u32 = 5;

/// Maximum failures before the session is wiped entirely.
const WIPE_THRESHOLD: u32 = 10;

/// Cooldown duration in seconds after hitting the lockout threshold.
const COOLDOWN_SECS: u64 = 30;

/// Prompts the user for their PIN before granting full access.
#[component]
pub fn PinGate() -> Element {
    let mut pin = use_signal(String::new);
    let mut error = use_signal(|| false);
    let mut internal_error = use_signal(|| None::<String>);
    let mut attempts = use_signal(|| 0u32);
    let mut state = use_signal(PinState::default);
    let mut lock_remaining = use_countdown(0);
    let mut attempts_loaded = use_signal(|| false);

    let username = SESSION.peek().pending_user().map_or_else(String::new, |u| u.username().to_string());

    // Load persisted attempt count on mount so brute-force tracking
    // survives app restarts.
    {
        let name = username.clone();
        use_resource(move || {
            let name = name.clone();
            async move {
                match store::load_pin_attempts(&name).await {
                    Ok(count) => {
                        if count > 0 {
                            attempts.set(count);
                            if count >= LOCKOUT_THRESHOLD && count % LOCKOUT_THRESHOLD == 0 {
                                let until = now_epoch_secs() + COOLDOWN_SECS;
                                state.set(PinState::Locked { until });
                                lock_remaining.set(COOLDOWN_SECS);
                            }
                        }
                        attempts_loaded.set(true);
                    }
                    Err(e) => {
                        attempts_loaded.set(true);
                        report_nonfatal(
                            "auth.pin_gate",
                            "Failed to load persisted PIN attempts",
                            e,
                        );
                    }
                }
            }
        });
    }

    use_effect(move || {
        let attempt = pin();
        if attempt.len() < 6 || lock_remaining() > 0 || !attempts_loaded() {
            error.set(false);
            return;
        }
        let Some(pending) = SESSION.peek().pending_user().cloned() else {
            return;
        };
        let pin_hash = pending.pin_hash().to_string();
        let name = pending.username().to_string();
        let epoch = session::current_epoch();
        error.set(false);
        internal_error.set(None);
        spawn(async move {
            let ok = match user::verify_pin_hash(&attempt, &pin_hash).await {
                Ok(ok) => ok,
                Err(e) => {
                    report_nonfatal("auth.pin_gate", "PIN verification failed", e);
                    internal_error.set(Some(
                        "Unable to verify PIN right now. Please try again.".to_string(),
                    ));
                    return;
                }
            };
            if !session::is_current(epoch)
                || pin.peek().as_str() != attempt
                || SESSION.peek().pending_user().is_none()
            {
                return;
            }
            if ok {
                if let Err(e) = store::clear_pin_attempts(&name).await {
                    report_nonfatal(
                        "auth.pin_gate",
                        "Failed to clear PIN attempts after success",
                        e,
                    );
                }
                finalize_admission(pending);
            } else {
                attempts.with_mut(|a| *a += 1);
                let count = attempts();
                if let Err(e) = store::store_pin_attempts(&name, count).await {
                    report_nonfatal("auth.pin_gate", "Failed to persist PIN attempts", e);
                }
                error.set(true);

                if count >= WIPE_THRESHOLD {
                    if let Err(e) = store::clear_pin_attempts(&name).await {
                        report_nonfatal(
                            "auth.pin_gate",
                            "Failed to clear PIN attempts during wipe",
                            e,
                        );
                    }
                    if let Err(e) = store::clear_last_active().await {
                        report_nonfatal(
                            "auth.pin_gate",
                            "Failed to clear last-active during PIN wipe",
                            e,
                        );
                    }
                    session::advance_epoch();
                    // Wipe session — force full password re-entry
                    state.set(PinState::Wiped);
                    abandon_second_factor();
                } else if count >= LOCKOUT_THRESHOLD && count % LOCKOUT_THRESHOLD == 0 {
                    let until = now_epoch_secs() + COOLDOWN_SECS;
                    state.set(PinState::Locked { until });
                    lock_remaining.set(COOLDOWN_SECS);
                    pin.set(String::new());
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
                // Wipe warning when approaching the threshold
                if (LOCKOUT_THRESHOLD..WIPE_THRESHOLD).contains(&current_attempts) {
                    p { class: "text-warning text-center mt-1",
                        "{WIPE_THRESHOLD - current_attempts} attempts remaining before session wipe"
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
