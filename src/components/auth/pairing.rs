// NOTE: This file is intentionally kept as a single module (~348 LOC) because
// ShareModeSection and PairModeSection are the only two modes of a single page
// (Pairing) with shared flow logic already extracted to pairing/flow.rs. Further
// splitting would fragment a cohesive two-branch UI without meaningful isolation.

//! Device pairing UI.
//!
//! - **Share** (logged in): generates a QR code + pairing PIN.
//! - **Pair** (not logged in): scan/paste data, enter PIN + password.

#[path = "pairing/flow.rs"]
mod flow;

use crate::{
    USER,
    components::shared::{CenteredPage, OrDividerLink, QrAcquireButtons, QrShareCard},
    helpers::hooks::use_countdown,
    storage::background_errors::report_nonfatal,
    platform::{deep_link, share, share_urls},
    user::crypto::PAIRING_TTL_SECS,
    user::validation::{validate_pairing_password, validate_pairing_payload, validate_pairing_pin},
};
use dioxus::prelude::*;
use std::borrow::Cow;

/// Pairing page shown in the auth flow for new-device login,
/// or from the account page on an existing device.
#[component]
pub fn Pairing() -> Element {
    let is_logged_in = use_memo(move || USER.read().is_some());
    let logged_in = is_logged_in();

    rsx! {
        if logged_in {
            div { class: "w-full min-h-[calc(100dvh-4rem-env(safe-area-inset-top))] grid place-items-center px-4",
                PairingFields { is_logged_in: true }
            }
        } else {
            CenteredPage {
                PairingFields { is_logged_in: false }
            }
        }
    }
}

#[component]
fn PairingFields(is_logged_in: bool) -> Element {
    rsx! {
        fieldset { class: "fieldset w-full max-w-xs mx-auto gap-2",
            if is_logged_in {
                ShareModeSection {}
            } else {
                PairModeSection {}
            }
            if is_logged_in {
                OrDividerLink { href: "/account", label: "Back to account" }
            } else {
                OrDividerLink { href: "/", label: "Back to login" }
            }
        }
    }
}

#[component]
fn ShareModeSection() -> Element {
    let mut share_data = use_signal(|| None::<flow::PairingShare>);
    let mut share_password = use_signal(String::new);
    let mut share_pw_error = use_signal(|| false);
    let mut share_gen_error = use_signal(|| None::<String>);
    let mut remaining_secs = use_countdown(0);
    let mut is_generating = use_signal(|| false);
    let mut last_share_attempt = use_signal(|| None::<String>);
    let mut generation = use_signal(|| 0u32);

    use_effect(move || {
        if remaining_secs() == 0 && share_data.peek().is_some() {
            share_data.set(None);
            last_share_attempt.set(None);
        }
    });

    use_effect(move || {
        let pw = share_password();
        if !flow::should_auto_generate_share(
            USER.read().is_some(),
            &pw,
            share_data.read().is_some(),
            is_generating(),
            last_share_attempt.read().as_deref(),
        ) {
            return;
        }
        is_generating.set(true);
        last_share_attempt.set(Some(pw.clone()));

        spawn(async move {
            if share_password.peek().as_str() != pw || share_data.peek().is_some() {
                is_generating.set(false);
                return;
            }

            match flow::generate_share(&pw).await {
                Ok(flow::ShareGenerationResult::WrongPassword) => share_pw_error.set(true),
                Ok(flow::ShareGenerationResult::Ready(data)) => {
                    share_pw_error.set(false);
                    share_data.set(Some(data));
                    remaining_secs.set(PAIRING_TTL_SECS);
                    generation.with_mut(|g| *g = g.wrapping_add(1));
                }
                Err(e) => {
                    report_nonfatal("auth.pairing", "Failed to generate pairing payload", &e);
                    share_gen_error.set(Some(
                        "Unable to generate pairing data right now. Please try again.".to_string(),
                    ));
                }
            }
            is_generating.set(false);
        });
    });

    rsx! {
        if let Some(sd) = share_data.read().clone() {
            QrShareCard {
                key: "{generation}",
                title: "Pairing QR",
                description: "Share this QR with your other device to log in.",
                webp: sd.qr.webp,
                link: sd.qr.link,
                copy_text: Some(sd.deep_link.clone()),
                share_text: Some({
                    share_urls::ShareBundle {
                        title: Some("Pair your device with oo".to_string()),
                        username: USER.peek().as_ref().map(|u| u.username().to_owned()),
                        deep_link: Some(sd.deep_link.clone()),
                        pin: Some(sd.pin.clone()),
                        remaining_secs: Some(remaining_secs()),
                    }
                    .to_multiline_text()
                }),
                download_filename: "oo-pairing.webp",
                details: {
                    let pin = sd.pin;
                    rsx! {
                    div { class: "flex items-center justify-center gap-3",
                        button {
                            class: "badge badge-neutral gap-1 cursor-pointer",
                            "aria-label": "Copy PIN to clipboard",
                            onclick: move |_| {
                                let pin = pin.clone();
                                async move { share::copy_to_clipboard(&pin).await; }
                            },
                            span { class: "icon-[heroicons--key]" }
                            "PIN: {pin}"
                        }
                        div { class: "badge badge-outline gap-1",
                            span { class: "icon-[heroicons--clock]" }
                            div { class: "countdown font-mono",
                                span { style: "--value:{remaining_secs() / 60};" }
                            }
                            span { ":" }
                            div { class: "countdown font-mono",
                                span { style: "--value:{remaining_secs() % 60};" }
                            }
                        }
                    }
                }},
            }
        } else {
            div {
                input {
                    r#type: "password",
                    class: "input input-sm validator w-full",
                    placeholder: "Account password",
                    autocomplete: "current-password",
                    required: true,
                    minlength: 8,
                    maxlength: 256,
                    value: share_password,
                    oninput: move |ev| {
                        share_gen_error.set(None);
                        share_pw_error.set(false);
                        last_share_attempt.set(None);
                        share_password.set(ev.value());
                    },
                }
                p { class: "validator-hint",
                    if share_pw_error() {
                        span { class: "text-error", "Incorrect password" }
                    } else {
                        "Required to encrypt pairing payload"
                    }
                }
            }
            if let Some(ref err) = *share_gen_error.read() {
                p { class: "text-error text-center", "{err}" }
            }
        }
    }
}

#[component]
fn PairModeSection() -> Element {
    let mut payload_input = use_signal(String::new);
    let mut pin_input = use_signal(String::new);
    let mut password_input = use_signal(String::new);
    let mut remember_me = use_signal(|| true);
    let mut scan_error = use_signal(|| None::<Cow<'static, str>>);
    let mut pair_error = use_signal(|| None::<Cow<'static, str>>);
    let mut is_pairing = use_signal(|| false);
    let mut last_pair_attempt = use_signal(|| None::<flow::PairAttempt>);

    use_resource(move || async move {
        deep_link::refresh_pending_action_if_empty();
        if let Some(payload) = deep_link::take_pair_action() {
            payload_input.set(flow::normalize_pairing_input(&payload));
        }
    });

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

    let mut reset_pair_state = move || {
        scan_error.set(None);
        pair_error.set(None);
        last_pair_attempt.set(None);
    };

    use_effect(move || {
        if !pair_valid() {
            pair_error.set(None);
            last_pair_attempt.set(None);
            return;
        }
        let attempt =
            flow::PairAttempt::new(payload_input(), pin_input(), password_input(), remember_me());
        if !flow::should_auto_pair(
            pair_valid(),
            is_pairing(),
            last_pair_attempt.read().as_ref(),
            &attempt,
        ) {
            return;
        }
        is_pairing.set(true);
        last_pair_attempt.set(Some(attempt.clone()));
        spawn(async move {
            if attempt.payload != *payload_input.peek()
                || attempt.pin != *pin_input.peek()
                || attempt.password != *password_input.peek()
                || attempt.remember_me != *remember_me.peek()
            {
                is_pairing.set(false);
                return;
            }
            if let Err(e) = flow::pair_device(&attempt).await {
                report_nonfatal("auth.pairing", "Pairing failed", &e);
                pair_error.set(Some(flow::pair_error_message(&e)));
            }
            is_pairing.set(false);
        });
    });

    rsx! {
        div {
            class: if !payload_valid() && !payload_input.read().is_empty() { "pair-scan-controls join w-full validator-error" } else { "pair-scan-controls join w-full" },
            input {
                r#type: "text",
                class: "input input-sm validator join-item w-full",
                placeholder: "Paste pairing code, deep link (oo://pair?…), or shared message",
                required: true,
                value: payload_input,
                oninput: move |ev| {
                    reset_pair_state();
                    payload_input.set(flow::normalize_pairing_input(&ev.value()));
                },
            }
            QrAcquireButtons {
                on_result: move |result: String| {
                    reset_pair_state();
                    payload_input.set(flow::normalize_pairing_input(&result));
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
                "Invalid pairing data format. Must be a valid oo:// link or base64-encoded payload."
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
                    reset_pair_state();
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
                    reset_pair_state();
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
                oninput: move |ev| remember_me.set(ev.checked()),
            }
            "Remember on this device"
        }

        if let Some(err) = pair_error() {
            div { class: "text-center text-error", "{err}" }
        }
    }
}
