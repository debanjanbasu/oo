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
    platform::{deep_link, share, share_urls},
    storage::background_errors::report_nonfatal,
    user::{
        clear_pending_admission_effects,
        crypto::{PAIRING_TTL_SECS, admit_user},
        stage_device_login,
        validation::{
            validate_pairing_password, validate_pairing_payload, validate_pairing_pin,
            validate_password,
        },
    },
};
use dioxus::{dioxus_core::Task, prelude::*};
use std::borrow::Cow;

fn begin_attempt(mut counter: Signal<u64>, mut active_attempt: Signal<Option<u64>>) -> u64 {
    let mut attempt_id = 0;
    counter.with_mut(|current| {
        *current = current.wrapping_add(1);
        attempt_id = *current;
    });
    active_attempt.set(Some(attempt_id));
    attempt_id
}

fn cancel_attempt(mut active_attempt: Signal<Option<u64>>) {
    active_attempt.set(None);
}

fn cancel_task(mut task: Signal<Option<Task>>) {
    if let Some(active_task) = task() {
        active_task.cancel();
        task.set(None);
    }
}

fn reset_pair_state(
    mut scan_error: Signal<Option<Cow<'static, str>>>,
    mut pair_error: Signal<Option<Cow<'static, str>>>,
    pair_task: Signal<Option<Task>>,
    active_pair_attempt: Signal<Option<u64>>,
    mut is_pairing: Signal<bool>,
) {
    scan_error.set(None);
    pair_error.set(None);
    cancel_task(pair_task);
    cancel_attempt(active_pair_attempt);
    clear_pending_admission_effects();
    is_pairing.set(false);
}

fn pair_attempt_matches_current(
    attempt: &flow::PairAttempt,
    payload: &str,
    pin: &str,
    password: &str,
    remember_me: bool,
) -> bool {
    attempt.payload == payload
        && attempt.pin == pin
        && attempt.password == password
        && attempt.remember_me == remember_me
}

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
    let share_password_valid = use_memo(move || validate_password(&share_password.read()));
    let share_attempt_counter = use_signal(|| 0_u64);
    let active_share_attempt = use_signal(|| None::<u64>);
    let mut qr_generation = use_signal(|| 0_u32);

    use_effect(move || {
        if remaining_secs() == 0 && share_data.peek().is_some() {
            share_data.set(None);
            cancel_attempt(active_share_attempt);
            is_generating.set(false);
        }
    });

    rsx! {
        if let Some(sd) = share_data.read().clone() {
            QrShareCard {
                key: "{qr_generation}",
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
                    }
                },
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
                        cancel_attempt(active_share_attempt);
                        is_generating.set(false);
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
            button {
                class: "btn btn-primary btn-sm w-full mt-2",
                disabled: !share_password_valid() || is_generating(),
                onclick: move |_| {
                    let password = share_password();
                    if !validate_password(&password) {
                        return;
                    }
                    share_gen_error.set(None);
                    share_pw_error.set(false);
                    let attempt_id = begin_attempt(share_attempt_counter, active_share_attempt);
                    is_generating.set(true);
                    spawn(async move {
                        let is_current = || {
                            active_share_attempt() == Some(attempt_id)
                                && share_password.peek().as_str() == password
                                && USER.peek().is_some()
                        };
                        let result = flow::generate_share(&password).await;
                        if !is_current() {
                            return;
                        }
                        match result {
                            Ok(flow::ShareGenerationResult::WrongPassword) => share_pw_error.set(true),
                            Ok(flow::ShareGenerationResult::Ready(data)) => {
                                share_pw_error.set(false);
                                share_data.set(Some(data));
                                remaining_secs.set(PAIRING_TTL_SECS);
                                qr_generation.with_mut(|value| *value = value.wrapping_add(1));
                            }
                            Err(e) => {
                                report_nonfatal(
                                    "auth.pairing",
                                    "Failed to generate pairing payload",
                                    &e,
                                );
                                share_gen_error.set(Some(
                                    "Unable to generate pairing data right now. Please try again."
                                        .to_string(),
                                ));
                            }
                        }
                        if is_current() {
                            cancel_attempt(active_share_attempt);
                            is_generating.set(false);
                        }
                    });
                },
                if is_generating() { "Generating…" } else { "Generate pairing QR" }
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
    let pair_attempt_counter = use_signal(|| 0_u64);
    let active_pair_attempt = use_signal(|| None::<u64>);
    let mut pair_task = use_signal(|| None::<Task>);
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
        reset_pair_state(
            scan_error,
            pair_error,
            pair_task,
            active_pair_attempt,
            is_pairing,
        );
        payload_input.set(flow::normalize_pairing_input(payload.as_ref()));
    });

    rsx! {
        div {
            class: if !payload_valid() && !payload_input.read().is_empty() { "pair-scan-controls join w-full validator-error" } else { "pair-scan-controls join w-full" },
            input {
                r#type: "text",
                class: "input input-sm validator join-item w-full",
                placeholder: "Paste pairing code, universal link, deep link, or shared message",
                required: true,
                value: payload_input,
                oninput: move |ev| {
                    reset_pair_state(
                        scan_error,
                        pair_error,
                        pair_task,
                        active_pair_attempt,
                        is_pairing,
                    );
                    payload_input.set(flow::normalize_pairing_input(&ev.value()));
                },
            }
            QrAcquireButtons {
                on_result: move |result: String| {
                    reset_pair_state(
                        scan_error,
                        pair_error,
                        pair_task,
                        active_pair_attempt,
                        is_pairing,
                    );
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
                    reset_pair_state(
                        scan_error,
                        pair_error,
                        pair_task,
                        active_pair_attempt,
                        is_pairing,
                    );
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
                    reset_pair_state(
                        scan_error,
                        pair_error,
                        pair_task,
                        active_pair_attempt,
                        is_pairing,
                    );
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
                    reset_pair_state(
                        scan_error,
                        pair_error,
                        pair_task,
                        active_pair_attempt,
                        is_pairing,
                    );
                    remember_me.set(ev.checked());
                },
            }
            "Remember on this device"
        }

        button {
            class: "btn btn-primary btn-sm w-full",
            disabled: !pair_valid() || is_pairing(),
            onclick: move |_| {
                if !pair_valid() {
                    return;
                }
                let attempt =
                    flow::PairAttempt::new(payload_input(), pin_input(), password_input(), remember_me());
                pair_error.set(None);
                cancel_task(pair_task);
                clear_pending_admission_effects();
                let attempt_id = begin_attempt(pair_attempt_counter, active_pair_attempt);
                is_pairing.set(true);
                pair_task.set(Some(spawn(async move {
                    let is_current = || {
                        active_pair_attempt() == Some(attempt_id)
                            && pair_attempt_matches_current(
                                &attempt,
                                payload_input.peek().as_str(),
                                pin_input.peek().as_str(),
                                password_input.peek().as_str(),
                                *remember_me.peek(),
                            )
                    };
                    let result = flow::pair_device(&attempt).await;
                    if !is_current() {
                        return;
                    }
                    match result {
                        Ok(flow::PreparedPairing {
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
                            cancel_attempt(active_pair_attempt);
                            is_pairing.set(false);
                            admit_user(user).await;
                        }
                        Err(e) => {
                            report_nonfatal("auth.pairing", "Pairing failed", &e);
                            if is_current() {
                                pair_error.set(Some(flow::pair_error_message(&e)));
                                cancel_attempt(active_pair_attempt);
                                is_pairing.set(false);
                            }
                        }
                    }
                    pair_task.set(None);
                })));
            },
            if is_pairing() { "Pairing…" } else { "Pair device" }
        }

        if let Some(err) = pair_error() {
            div { class: "text-center text-error", "{err}" }
        }
    }
}
