use dioxus::prelude::*;

use crate::{
    USER,
    components::shared::QrShareCard,
    helpers::hooks::use_countdown,
    platform::{share, share_urls},
    storage::background_errors::report_nonfatal,
    user::{crypto::PAIRING_TTL_SECS, validation::validate_password},
};

use super::{PairingShare, ShareGenerationResult, generate_share};
use crate::components::auth::use_latest_attempt_controller;

#[component]
pub(super) fn ShareModeSection() -> Element {
    let mut share_data = use_signal(|| None::<PairingShare>);
    let mut share_password = use_signal(String::new);
    let mut share_pw_error = use_signal(|| false);
    let mut share_gen_error = use_signal(|| None::<String>);
    let mut remaining_secs = use_countdown(0);
    let share_password_valid = use_memo(move || validate_password(&share_password.read()));
    let share_attempt = use_latest_attempt_controller();
    let mut qr_generation = use_signal(|| 0_u32);

    use_effect(move || {
        if remaining_secs() == 0 && share_data.peek().is_some() {
            share_data.set(None);
            share_attempt.cancel();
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
                        share_attempt.cancel();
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
                class: "btn btn-secondary btn-sm w-full mt-2",
                disabled: !share_password_valid() || share_attempt.is_busy(),
                onclick: move |_| {
                    let password = share_password();
                    if !validate_password(&password) {
                        return;
                    }
                    if share_gen_error.peek().is_some() {
                        share_gen_error.set(None);
                    }
                    if share_pw_error() {
                        share_pw_error.set(false);
                    }
                    let attempt_id = share_attempt.begin();
                    share_attempt.replace_task(spawn(async move {
                        let is_current = || {
                            share_attempt.is_current(attempt_id)
                                && share_password.peek().as_str() == password
                                && USER.peek().is_some()
                        };
                        let result = generate_share(&password).await;
                        if !is_current() {
                            return;
                        }
                        match result {
                            Ok(ShareGenerationResult::WrongPassword) => share_pw_error.set(true),
                            Ok(ShareGenerationResult::NotOnboarded) => {
                                share_gen_error.set(Some(
                                    "Your identity hasn't been published to the network yet. Connect online to complete setup before pairing."
                                        .to_string(),
                                ));
                            }
                            Ok(ShareGenerationResult::Ready(data)) => {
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
                        share_attempt.finish(attempt_id);
                    }));
                },
                if share_attempt.is_busy() { "Generating…" } else { "Generate pairing QR" }
            }
            if let Some(ref err) = *share_gen_error.read() {
                p { class: "text-error text-center", "{err.to_string()}" }
            }
        }
    }
}
