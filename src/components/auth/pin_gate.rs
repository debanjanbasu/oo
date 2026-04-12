//! PIN verification gate. Shown after successful credential check when
//! biometric authentication is unavailable or not enabled.
//!
//! Brute-force tracking is delegated to [`user::verify_pin`] which persists
//! attempt counts and locks out after 10 failures. This component only
//! maintains a local attempt counter for UI feedback (cooldown timer,
//! remaining-attempts warning, session wipe on lockout).

use crate::{
    components::shared::CenteredPage,
    config,
    helpers::{async_utils::{now_epoch_secs, sleep_ms}, hooks::use_countdown, spawn},
    session::{epoch as session, phase::{abandon_second_factor, SESSION}},
    storage::background_errors::report_nonfatal,
    user::{self, crypto::finalize_admission, store},
};
use dioxus::prelude::*;

const PIN_DEBOUNCE_MS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PinState {
    #[default]
    Editing,
    Locked {
        until: u64,
    },
    Wiped,
}

/// Prompts the user for their PIN before granting full access.
#[component]
pub fn PinGate() -> Element {
    let mut pin = use_signal(String::new);
    let mut error = use_signal(|| false);
    let mut internal_error = use_signal(|| None::<String>);
    let mut attempts = use_signal(|| 0u32);
    let mut state = use_signal(PinState::default);
    let mut lock_remaining = use_countdown(0);
    let mut generation = use_signal(|| 0u64);
    let mut verifying = use_signal(|| false);

    let username = SESSION
        .peek()
        .pending_user()
        .map_or_else(String::new, |u| u.username().to_string());

    use_effect(move || {
        let attempt = pin();
        if attempt.len() < config::validation::PIN_MIN_LEN || lock_remaining() > 0 {
            error.set(false);
            return;
        }
        generation.set(generation().wrapping_add(1));
        let snap = generation();
        let Some(pending) = SESSION.peek().pending_user().cloned() else {
            return;
        };
        let name = pending.username().to_string();
        let epoch = session::current_epoch();
        error.set(false);
        internal_error.set(None);
        spawn(async move {
            sleep_ms(PIN_DEBOUNCE_MS).await;
            if generation() != snap || verifying() {
                return;
            }
            verifying.set(true);
            let result = user::verify_pin(&name, &attempt).await;
            verifying.set(false);
            if !session::is_current(epoch)
                || pin.peek().as_str() != attempt
                || SESSION.peek().pending_user().is_none()
            {
                return;
            }
            match result {
                Ok(true) => {
                    finalize_admission(pending);
                }
                Ok(false) => {
                    attempts.with_mut(|a| *a += 1);
                    let count = attempts();
                    error.set(true);

                    if count >= config::pin_gate::WIPE_THRESHOLD {
                        if let Err(e) = store::clear_last_active().await {
                            report_nonfatal(
                                "auth.pin_gate",
                                "Failed to clear last-active during PIN wipe",
                                e,
                            );
                        }
                        session::advance_epoch();
                        state.set(PinState::Wiped);
                        abandon_second_factor();
                    } else if count >= config::pin_gate::LOCKOUT_THRESHOLD && count % config::pin_gate::LOCKOUT_THRESHOLD == 0 {
                        let until = now_epoch_secs() + config::pin_gate::COOLDOWN_SECS;
                        state.set(PinState::Locked { until });
                        lock_remaining.set(config::pin_gate::COOLDOWN_SECS);
                        pin.set(String::new());
                    }
                }
                Err(e) => {
                    // verify_pin returns Err when locked out (too many attempts)
                    if let Err(e) = store::clear_last_active().await {
                        report_nonfatal(
                            "auth.pin_gate",
                            "Failed to clear last-active during PIN lockout wipe",
                            e,
                        );
                    }
                    dioxus::logger::tracing::warn!("PIN locked out: {e}");
                    session::advance_epoch();
                    state.set(PinState::Wiped);
                    abandon_second_factor();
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
