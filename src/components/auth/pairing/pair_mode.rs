use std::borrow::Cow;

use dioxus::{logger::tracing::warn, prelude::*};

use crate::{
    components::shared::QrAcquireButtons,
    helpers::hooks::use_countdown,
    platform::deep_link,
    storage::background_errors::report_nonfatal,
    user::{
        clear_pending_admission_effects,
        crypto::admit_user,
        stage_device_login,
        validation::{validate_pairing_password, validate_pairing_payload, validate_pairing_pin},
    },
};

use super::{
    PairAttempt, PreparedPairing, normalize_pairing_input, pair_attempt_matches_current,
    pair_device, pair_error_message, reset_pair_state,
};
use crate::components::auth::use_latest_attempt_controller;

#[component]
pub(super) fn PairModeSection() -> Element {
    let mut payload_input = use_signal(String::new);
    let mut pin_input = use_signal(String::new);
    let mut password_input = use_signal(String::new);
    let mut remember_me = use_signal(|| true);
    let mut scan_error = use_signal(|| None::<Cow<'static, str>>);
    let mut pair_error = use_signal(|| None::<Cow<'static, str>>);
    let mut cooldown_remaining = use_countdown(0);
    let pair_attempt = use_latest_attempt_controller();
    let mut claimed_action = deep_link::use_claimed_action(deep_link::DeepLinkOwner::Pairing);

    let payload_valid = use_memo(move || {
        let payload = payload_input.read();
        payload.is_empty() || validate_pairing_payload(&payload)
    });

    let pin_valid = use_memo(move || {
        let pin = pin_input.read();
        pin.is_empty() || validate_pairing_pin(&pin)
    });

    let password_valid = use_memo(move || {
        let pw = password_input.read();
        pw.is_empty() || validate_pairing_password(&pw)
    });

    let pair_valid = use_memo(move || {
        validate_pairing_payload(&payload_input.read())
            && validate_pairing_pin(&pin_input.read())
            && validate_pairing_password(&password_input.read())
    });

    use_effect(move || {
        let Some(deep_link::DeepLinkAction::Pair { payload }) = claimed_action() else {
            return;
        };
        claimed_action.set(None);
        reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
        payload_input.set(normalize_pairing_input(payload.as_ref()));
        warn!("Applied pairing deep link payload to pairing form");
    });

    rsx! {
        div {
            class: if !payload_valid() && !payload_input.read().is_empty() { "pair-scan-controls join w-full validator-error" } else { "pair-scan-controls join w-full" },
            input {
                r#type: "text",
                id: "pairing-payload-input",
                "aria-label": "Pairing payload",
                class: "input input-sm validator join-item w-full",
                placeholder: "Paste pairing code, universal link, deep link, or shared message",
                required: true,
                value: payload_input,
                oninput: move |ev| {
                    reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
                    payload_input.set(normalize_pairing_input(&ev.value()));
                },
            }
            QrAcquireButtons {
                on_result: move |result: String| {
                    reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
                    payload_input.set(normalize_pairing_input(&result));
                },
                on_error: move |msg: String| {
                    scan_error.set(Some(Cow::from(msg)));
                },
                scan_aria_label: "Scan pairing QR code",
                upload_aria_label: "Upload pairing QR image",
            }
        }
        if let Some(err) = scan_error() {
            div { class: "text-error", "aria-live": "polite", "{err}" }
        } else if !payload_valid() && !payload_input.read().is_empty() {
            p { class: "validator-hint text-error",
                "Invalid pairing data format. Must be a valid oo:// link, oo-app.pages.dev link, or base64-encoded payload."
            }
        } else {
            p { class: "validator-hint", "Paste a link, scan a QR code, or upload a QR image" }
        }
        div {
            class: if !pin_valid() && !pin_input.read().is_empty() { "validator-error" } else { "" },
            input {
                r#type: "text",
                class: "input input-sm validator w-full",
                placeholder: "Dynamic Pairing PIN (6 digits)",
                required: true,
                maxlength: 6,
                minlength: 6,
                inputmode: "numeric",
                pattern: "[0-9]*",
                value: pin_input,
                oninput: move |ev| {
                    reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
                    pin_input.set(ev.value());
                },
            }
            if !pin_valid() && !pin_input.read().is_empty() {
                p { class: "validator-hint text-error", "PIN must be exactly 6 digits" }
            } else {
                p { class: "validator-hint",
                    "Temporary pairing PIN (6 digits) from the other device, not your login PIN"
                }
            }
        }
        div {
            class: if !password_valid() && !password_input.read().is_empty() { "validator-error" } else { "" },
            input {
                r#type: "password",
                class: "input input-sm validator w-full",
                placeholder: "Account password",
                autocomplete: "current-password",
                required: true,
                minlength: 8,
                maxlength: 256,
                value: password_input,
                oninput: move |ev| {
                    reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
                    password_input.set(ev.value());
                },
            }
            if !password_valid() && !password_input.read().is_empty() {
                p { class: "validator-hint text-error", "8-256 chars, with digit, lower, upper & special" }
            } else {
                p { class: "validator-hint", "Your existing account password" }
            }
        }

        label { class: "label cursor-pointer gap-4 justify-center my-4",
            input {
                r#type: "checkbox",
                class: "checkbox checkbox-xs",
                checked: remember_me,
                "aria-label": "Remember on this device",
                oninput: move |ev| {
                    reset_pair_state(scan_error, pair_error, cooldown_remaining, pair_attempt);
                    remember_me.set(ev.checked());
                },
            }
            "Remember on this device"
        }

        button {
            class: "btn btn-secondary btn-sm w-full",
            disabled: !pair_valid() || pair_attempt.is_busy(),
            onclick: move |_| {
                if !pair_valid() {
                    return;
                }
                let attempt =
                    PairAttempt::new(payload_input(), pin_input(), password_input(), remember_me());
                if pair_error.peek().is_some() {
                    pair_error.set(None);
                }
                clear_pending_admission_effects();
                let attempt_id = pair_attempt.begin();
                pair_attempt.replace_task(spawn(async move {
                    let is_current = || {
                        pair_attempt.is_current(attempt_id)
                            && pair_attempt_matches_current(
                                &attempt,
                                payload_input.peek().as_str(),
                                pin_input.peek().as_str(),
                                password_input.peek().as_str(),
                                *remember_me.peek(),
                            )
                    };
                    let result = pair_device(&attempt).await;
                    if !is_current() {
                        return;
                    }
                    match result {
                        Ok(PreparedPairing {
                            user,
                            dht_key,
                            app_state,
                        }) => {
                            let mut user = user;
                            stage_device_login(
                                &mut user,
                                dht_key,
                                app_state,
                                &attempt.password,
                                attempt.remember_me,
                            )
                            .await;
                            if !is_current() {
                                clear_pending_admission_effects();
                                return;
                            }
                            admit_user(user).await;
                        }
                        Err(e) => {
                            report_nonfatal("auth.pairing", "Pairing failed", &e);
                            if is_current() {
                                if let Some(secs) = e.cooldown_remaining_secs() {
                                    cooldown_remaining.set(secs);
                                }
                                pair_error.set(Some(pair_error_message(&e)));
                            }
                        }
                    }
                    pair_attempt.finish(attempt_id);
                }));
            },
            if pair_attempt.is_busy() { "Pairing…" } else { "Pair device" }
        }

        if let Some(err) = pair_error() {
            div { class: "text-center text-error", "{err}" }
        }
    }
}
