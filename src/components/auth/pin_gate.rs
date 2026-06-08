//! PIN verification gate. Shown after successful credential check when
//! biometric authentication is unavailable or not enabled.
//!
//! Brute-force tracking is delegated to [`user::verify_pin`] which persists
//! both failed-attempt counts and cooldown timing, so remounts/restarts cannot
//! bypass lockout.

use crate::{
    components::shared::{CenteredPage, use_form_field_manual},
    config,
    helpers::{async_utils::now_epoch_secs, hooks::use_countdown, spawn},
    session::{
        epoch as session,
        phase::{SESSION, abandon_second_factor},
    },
    user::{
        self, User,
        crypto::finalize_admission,
        password::{PinStatus, PinVerifyResult, pin_status},
        store,
    },
};
use dioxus::{logger::tracing::warn, prelude::*};

/// One-shot flash message shown on the login page after a PIN-gate wipe.
/// Consumed (cleared) by `LoginSignup` on mount.
pub static PIN_WIPE_FLASH: GlobalSignal<bool> = Signal::global(|| false);

fn cooldown_remaining(until: u64) -> u64 {
    until.saturating_sub(now_epoch_secs())
}

fn pending_user_matches(expected: &str) -> bool {
    SESSION
        .peek()
        .pending_user()
        .is_some_and(|user| user.username() == expected)
}

const PIN_INTERNAL_ERROR_MESSAGE: &str = "Unable to verify PIN right now. Please try again.";

/// Unified error state for the PIN gate — replaces separate `error: bool` +
/// `internal_error: Option<String>` signals.
#[derive(Clone)]
enum PinError {
    Incorrect,
    Internal(String),
}

#[derive(Clone, Copy)]
struct PinGateViewState {
    attempts: u32,
    lock_remaining: u64,
    show_incorrect: bool,
    clear_pin: bool,
    exhausted: bool,
}

impl PinGateViewState {
    const fn ready(attempts: u32) -> Self {
        Self {
            attempts,
            lock_remaining: 0,
            show_incorrect: false,
            clear_pin: false,
            exhausted: false,
        }
    }

    const fn exhausted() -> Self {
        Self {
            attempts: config::pin_gate::MAX_PIN_ATTEMPTS,
            lock_remaining: 0,
            show_incorrect: false,
            clear_pin: true,
            exhausted: true,
        }
    }

    fn from_status(status: PinStatus) -> Self {
        match status {
            PinStatus::Ready { attempts } => Self::ready(attempts),
            PinStatus::Cooldown { attempts, until } => Self {
                attempts,
                lock_remaining: cooldown_remaining(until),
                show_incorrect: false,
                clear_pin: true,
                exhausted: false,
            },
            PinStatus::Exhausted => Self::exhausted(),
        }
    }

    fn from_verify_result(result: PinVerifyResult) -> Option<Self> {
        match result {
            PinVerifyResult::Verified => None,
            PinVerifyResult::Incorrect { attempts } => Some(Self {
                attempts,
                lock_remaining: 0,
                show_incorrect: true,
                clear_pin: true,
                exhausted: false,
            }),
            PinVerifyResult::Cooldown { attempts, until } => Some(Self {
                attempts,
                lock_remaining: cooldown_remaining(until),
                show_incorrect: false,
                clear_pin: true,
                exhausted: false,
            }),
            PinVerifyResult::Exhausted => Some(Self::exhausted()),
        }
    }
}

fn apply_pin_gate_view_state(
    state: PinGateViewState,
    mut pin: Signal<String>,
    mut pin_error: Signal<Option<PinError>>,
    mut attempts: Signal<u32>,
    mut lock_remaining: Signal<u64>,
) -> bool {
    attempts.set(state.attempts);
    pin_error.set(if state.show_incorrect {
        Some(PinError::Incorrect)
    } else {
        None
    });
    lock_remaining.set(state.lock_remaining);
    if state.clear_pin {
        pin.set(String::new());
    }
    state.exhausted
}

fn set_pin_internal_error(
    clear_pin: bool,
    mut pin: Signal<String>,
    mut pin_error: Signal<Option<PinError>>,
    mut lock_remaining: Signal<u64>,
) {
    pin_error.set(Some(PinError::Internal(
        PIN_INTERNAL_ERROR_MESSAGE.to_string(),
    )));
    lock_remaining.set(0);
    if clear_pin {
        pin.set(String::new());
    }
}

async fn wipe_pending_session() {
    *PIN_WIPE_FLASH.write() = true;
    crate::nonfatal!("auth.pin_gate", "Failed to clear last-active during PIN wipe", store::clear_last_active().await);
    abandon_second_factor();
}

/// Prompts the user for their PIN before granting full access.
#[component]
pub fn PinGate() -> Element {
    let mut pin_handle = use_form_field_manual("", |v| {
        if v.len() >= config::validation::PIN_MIN_LEN {
            None
        } else {
            Some("6 or more digits")
        }
    });
    let mut pin_error = use_signal(|| None::<PinError>);
    let attempts = use_signal(|| 0u32);
    let lock_remaining = use_countdown(0);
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
                Ok(status) => {
                    if apply_pin_gate_view_state(
                        PinGateViewState::from_status(status),
                        pin_handle.value,
                        pin_error,
                        attempts,
                        lock_remaining,
                    ) {
                        warn!(
                            "PIN attempts already exhausted for pending session {}",
                            name.as_ref()
                        );
                        wipe_pending_session().await;
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to load PIN attempt state for {}: {e:#}",
                        name.as_ref()
                    );
                    set_pin_internal_error(false, pin_handle.value, pin_error, lock_remaining);
                }
            }
        });
    });

    let should_verify = use_memo(move || {
        (pin_handle.is_valid)() && lock_remaining() == 0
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
        let attempt = (pin_handle.value)();
        pin_error.set(None);
        verifying.set(true);
        spawn(async move {
            let result = user::verify_pin(&name, &attempt).await;
            if !session::is_current(epoch)
                || (pin_handle.value)().as_str() != attempt
                || !pending_user_matches(&name)
            {
                verifying.set(false);
                return;
            }
            match result {
                Ok(PinVerifyResult::Verified) => {
                    finalize_admission(pending).await;
                }
                Ok(result) => {
                    if let Some(view_state) = PinGateViewState::from_verify_result(result)
                        && apply_pin_gate_view_state(
                            view_state,
                            pin_handle.value,
                            pin_error,
                            attempts,
                            lock_remaining,
                        )
                    {
                        warn!("PIN attempts exhausted for pending session {name}");
                        wipe_pending_session().await;
                    }
                }
                Err(e) => {
                    warn!("Failed to verify PIN for {name}: {e:#}");
                    set_pin_internal_error(true, pin_handle.value, pin_error, lock_remaining);
                }
            }
            verifying.set(false);
        });
    });

    let remaining = lock_remaining();
    let is_locked = remaining > 0;
    let current_attempts = attempts();
    let is_incorrect = matches!(pin_error(), Some(PinError::Incorrect));

    rsx! {
        CenteredPage {
            fieldset {
                class: "fieldset w-full max-w-xs gap-2",
                p { class: "text-center mb-2", "{username}" }
                div {
                    label {
                        class: "input input-sm validator w-full",
                        class: if is_incorrect { "validator-error" },
                        span {
                            class: "icon-[line-md--hash-small]",
                            "aria-hidden": "true",
                        }
                        input {
                            r#type: "password",
                            id: "pin-gate-input",
                            inputmode: "numeric",
                            "aria-label": "PIN",
                            placeholder: "PIN",
                            value: "{pin_handle.value}",
                            required: true,
                            disabled: is_locked,
                            pattern: "[0-9]{{6,}}",
                            autofocus: true,
                            oninput: move |ev: FormEvent| {
                                pin_error.set(None);
                                pin_handle.value.set(ev.value());
                            },
                        }
                    }
                    p { class: "validator-hint",
                        if let Some(PinError::Internal(ref err)) = pin_error() {
                            span { class: "text-error", "{err}" }
                        } else if is_locked {
                            "Too many attempts. Try again in {remaining}s"
                        } else if is_incorrect {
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