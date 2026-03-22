//! PIN verification gate. Shown after successful credential check when
//! biometric authentication is unavailable or not enabled.

use crate::{components::shared::CenteredPage, helpers::biometric, models::user, PENDING_USER, USER};
use dioxus::prelude::{spawn as dioxus_spawn, *};

/// Prompts the user for their PIN before granting full access.
#[component]
pub fn PinGate() -> Element {
    let mut pin = use_signal(String::new);
    let mut error = use_signal(|| false);

    let username = PENDING_USER
        .read()
        .as_ref()
        .map(|u| u.username().to_string())
        .unwrap_or_default();

    // Reactive: verify PIN as the user types, just like login auto-checks credentials.
    use_effect(move || {
        let attempt = pin();
        if attempt.len() < 6 {
            error.set(false);
            return;
        }
        let Some(pending) = PENDING_USER.with(Clone::clone) else {
            return;
        };
        let pin_hash = pending.pin_hash().to_string();
        error.set(false);
        dioxus_spawn(async move {
            let ok = user::verify_pin_hash(&attempt, &pin_hash).await.unwrap_or(false);
            if pin.peek().as_str() != attempt {
                return;
            }
            if ok {
                PENDING_USER.with_mut(|p| *p = None);
                USER.with_mut(|u| *u = Some(pending));
            } else {
                error.set(true);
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
            PENDING_USER.with_mut(|p| *p = None);
            USER.with_mut(|u| *u = Some(user));
        }
    });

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
                            pattern: "[0-9]{{6,}}",
                            autofocus: true,
                            oninput: move |ev| pin.set(ev.value()),
                        }
                    }
                    p { class: "validator-hint",
                        if error() {
                            "Incorrect PIN"
                        } else {
                            "6 or more digits"
                        }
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
