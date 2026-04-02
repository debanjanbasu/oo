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
    helpers::{async_utils::now_epoch_secs, biometric, hooks::use_countdown, spawn},
    models::user::{self, store},
    PENDING_USER, USER,
};
use dioxus::prelude::*;
use dioxus::logger::tracing::warn;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PinState {
    #[default]
    Editing,
    Locked { until: u64 },
    Wiped,
}

impl PinState {
    const fn is_locked(&self) -> bool {
        matches!(self, Self::Locked { .. })
    }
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
    let mut attempts = use_signal(|| 0u32);
    let mut state = use_signal(PinState::default);
    let mut lock_remaining = use_countdown(0);

    let username = {
        let guard = PENDING_USER.read();
        guard.as_ref().map_or_else(String::new, |u| u.username().to_string())
    };

    // Load persisted attempt count on mount so brute-force tracking
    // survives app restarts.
    {
        let name = username.clone();
        use_resource(move || {
            let name = name.clone();
            async move {
                if let Ok(count) = store::load_pin_attempts(&name).await
                    && count > 0
                {
                    attempts.set(count);
                    // Re-apply lockout if we were already past the threshold
                    if count >= LOCKOUT_THRESHOLD && count % LOCKOUT_THRESHOLD == 0 {
                        let until = now_epoch_secs() + COOLDOWN_SECS;
                        state.set(PinState::Locked { until });
                        lock_remaining.set(COOLDOWN_SECS);
                    }
                }
            }
        });
    }

    // Reactive: verify PIN as the user types, just like login auto-checks credentials.
    use_effect(move || {
        let attempt = pin();
        if attempt.len() < 6 || state().is_locked() {
            error.set(false);
            return;
        }
        let Some(pending) = PENDING_USER.with(Clone::clone) else {
            return;
        };
        let pin_hash = pending.pin_hash().to_string();
        let name = pending.username().to_string();
        error.set(false);
        spawn(async move {
            let ok = user::verify_pin_hash(&attempt, &pin_hash).await.unwrap_or(false);
            if pin.peek().as_str() != attempt {
                return;
            }
            if ok {
                if PENDING_USER.read().is_none() {
                    return; // Already admitted by the other path
                }
                if let Err(e) = store::clear_pin_attempts(&name).await {
                    warn!("Failed to clear PIN attempts after successful PIN verification: {e}");
                }
                PENDING_USER.with_mut(|p| *p = None);
                USER.with_mut(|u| *u = Some(pending));
            } else {
                attempts.with_mut(|a| *a += 1);
                let count = attempts();
                if let Err(e) = store::store_pin_attempts(&name, count).await {
                    warn!("Failed to persist PIN attempt count: {e}");
                }
                error.set(true);

            if count >= WIPE_THRESHOLD {
                if let Err(e) = store::clear_pin_attempts(&name).await {
                    warn!("Failed to clear PIN attempts during session wipe: {e}");
                }
                if let Err(e) = store::clear_last_active().await {
                    warn!("Failed to clear last active user during session wipe: {e}");
                }
                // Wipe session — force full password re-entry
                state.set(PinState::Wiped);
                PENDING_USER.with_mut(|p| *p = None);
            } else if count >= LOCKOUT_THRESHOLD && count % LOCKOUT_THRESHOLD == 0 {
                    let until = now_epoch_secs() + COOLDOWN_SECS;
                    state.set(PinState::Locked { until });
                    lock_remaining.set(COOLDOWN_SECS);
                    pin.set(String::new());
                }
            }
        });
    });

    // Try biometric again in case it was missed during the initial transition
    use_resource(move || async move {
        let Some(user) = PENDING_USER.with(Clone::clone) else {
            return;
        };
        if !user.biometrics_enabled() || !biometric::can_check() {
            return;
        }
        let success = biometric::authenticate_async("Verify your identity").await;
        if success {
            if PENDING_USER.read().is_none() {
                return; // Already admitted by the other path
            }
            if let Err(e) = store::clear_pin_attempts(user.username()).await {
                warn!("Failed to clear PIN attempts after biometric auth: {e}");
            }
            PENDING_USER.with_mut(|p| *p = None);
            USER.with_mut(|u| *u = Some(user));
        }
    });

    let remaining = lock_remaining();
    let is_locked = remaining > 0;
    let current_attempts = attempts();

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-md gap-2 text-xs",
                p { class: "text-center font-semibold mb-2", "{username}" }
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
                            oninput: move |ev| pin.set(ev.value()),
                        }
                    }
                    p { class: "validator-hint",
                        if is_locked {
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
                    class: "btn btn-ghost btn-sm btn-block",
                    onclick: move |_| {
                        PENDING_USER.with_mut(|p| *p = None);
                    },
                    "Use a different account"
                }
            }
        }
    }
}
