//! Device pairing UI.
//!
//! - **Share** (logged in): generates a QR code + pairing PIN.
//! - **Pair** (not logged in): scan/paste data, enter PIN + password.

use crate::{
    components::shared::{CenteredPage, OrDividerLink},
    helpers::{
        auth::admit_user,
        deep_link,
        pairing::{decrypt_pairing_payload, generate_pairing_payload, parse_pairing_url},
        qr::render_svg,
        qr_scanner,
    },
    models::user,
    USER,
};
use anyhow::Context;
use dioxus::prelude::*;
use std::str::FromStr;
use veilid_core::RecordKey;

/// Pairing page shown in the auth flow for new-device login,
/// or from the account page on an existing device.
#[component]
pub fn Pairing() -> Element {
    let mut error = use_signal(|| None::<String>);
    let mut loading = use_signal(|| false);
    let mut scanning = use_signal(|| false);

    // Share mode: (svg, pin) once generated
    let mut share_data = use_signal(|| None::<(String, String)>);
    let mut share_password = use_signal(String::new);

    // Pair mode form inputs
    let mut payload_input = use_signal(String::new);
    let mut pin_input = use_signal(String::new);
    let mut password_input = use_signal(String::new);
    let can_scan = qr_scanner::can_scan();
    let can_upload = qr_scanner::can_decode_image_file();
    let show_web_scan_overlay = cfg!(target_arch = "wasm32");

    use_resource(move || async move {
        let pending = deep_link::pending_url();
        if pending.is_empty() {
            return;
        }
        payload_input.set(
            parse_pairing_url(&pending)
                .map(String::from)
                .unwrap_or(pending),
        );
    });

    let on_generate = move |_| {
        loading.set(true);
        error.set(None);
        let password = share_password();
        async move {
            let result: anyhow::Result<(String, String)> = async {
                let user_ref = USER.read();
                let current_user = user_ref.as_ref().context("Not logged in")?;
                let dht_key_str = current_user.dht_key();
                anyhow::ensure!(!dht_key_str.is_empty(), "No DHT identity — complete onboarding first");
                let dht_key = RecordKey::from_str(dht_key_str)
                    .map_err(|_| anyhow::anyhow!("Invalid DHT key"))?;
                let keypair = current_user
                    .keypair
                    .clone()
                    .context("Keypair not decrypted")?;
                let username = current_user.username().to_string();
                drop(user_ref);
                anyhow::ensure!(
                    user::verify_password(&username, &password).await?,
                    "Invalid account password"
                );
                let (payload, pin) = generate_pairing_payload(&dht_key, &keypair, &password).await?;
                let svg = render_svg(&payload)?;
                Ok((svg, pin))
            }
            .await;
            match result {
                Ok(data) => share_data.set(Some(data)),
                Err(e) => error.set(Some(e.to_string())),
            }
            loading.set(false);
        }
    };

    let on_scan = move |_| {
        error.set(None);
        scanning.set(true);
        async move {
            let result = qr_scanner::scan_async().await;
            scanning.set(false);
            if result.is_empty() {
                error.set(Some("No QR code detected from camera".to_string()));
                return;
            }
            payload_input.set(
                parse_pairing_url(&result)
                    .map(String::from)
                    .unwrap_or(result),
            );
        }
    };

    let on_cancel_scan = move |_| {
        qr_scanner::stop_scan();
        scanning.set(false);
    };

    let on_pair = move |_| {
        loading.set(true);
        error.set(None);
        let payload = payload_input();
        let pin = pin_input();
        let password = password_input();
        async move {
            let data = parse_pairing_url(&payload)
                .map(String::from)
                .unwrap_or(payload);
            let result: anyhow::Result<()> = async {
                let (dht_key, keypair) = decrypt_pairing_payload(&data, &pin, &password).await?;
                let user = user::new_device_login(dht_key, keypair, &password, true).await?;
                admit_user(user).await;
                Ok(())
            }
            .await;
            if let Err(e) = result {
                error.set(Some(e.to_string()));
            }
            loading.set(false);
        }
    };

    let on_upload = move |_| {
        error.set(None);
        async move {
            let result = qr_scanner::decode_image_file().await;
            if result.is_empty() {
                error.set(Some(
                    "No QR code found in the selected image (or no file selected)".to_string(),
                ));
                return;
            }
            payload_input.set(
                parse_pairing_url(&result)
                    .map(String::from)
                    .unwrap_or(result),
            );
        }
    };

    let pair_valid = use_memo(move || {
        !payload_input.read().is_empty()
            && pin_input.read().len() == 6
            && password_input.read().len() >= 8
    });

    let is_logged_in = USER.read().is_some();

    rsx! {
        if scanning() && show_web_scan_overlay {
            div { class: "fixed inset-0 z-50 bg-black flex flex-col items-center justify-center",
                video {
                    id: "qr-preview",
                    autoplay: true,
                    "playsinline": "true",
                    class: "w-full max-w-sm rounded-box",
                }
                p { class: "text-white/70 mt-4", "Point your camera at the QR code" }
                button {
                    class: "btn btn-ghost btn-sm text-white mt-4",
                    onclick: on_cancel_scan,
                    "Cancel"
                }
            }
        }
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-sm gap-2",
                if is_logged_in {
                    if let Some((svg, pin)) = &*share_data.read() {
                        div {
                            class: "flex justify-center",
                            dangerous_inner_html: "{svg}",
                        }
                        p { class: "tracking-widest font-bold text-center",
                            "{pin}"
                        }
                        p { class: "text-center",
                            "Share this PIN with your new device"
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
                                oninput: move |ev| share_password.set(ev.value()),
                            }
                            p { class: "validator-hint",
                                "Required to encrypt pairing payload"
                            }
                        }
                        button {
                            class: "btn btn-sm btn-primary w-full",
                            disabled: loading() || share_password.read().len() < 8,
                            onclick: on_generate,
                            if loading() {
                                "Generating…"
                            } else {
                                "Generate Pairing Code"
                            }
                        }
                    }
                } else {
                    div { class: "join w-full",
                        input {
                            r#type: "text",
                            class: "input input-sm validator join-item w-full",
                            placeholder: "Pairing data or oo:// link",
                            required: true,
                            value: payload_input,
                            oninput: move |ev| payload_input.set(ev.value()),
                        }
                        if can_scan {
                            button {
                                class: "btn btn-secondary btn-sm btn-square join-item",
                                "aria-label": "Scan QR from camera",
                                onclick: on_scan,
                                span {
                                    class: "icon-[heroicons--qr-code] size-5",
                                    "aria-hidden": "true",
                                }
                            }
                        }
                        if can_upload {
                            button {
                                class: "btn btn-secondary btn-sm btn-square join-item",
                                "aria-label": "Upload QR image",
                                onclick: on_upload,
                                span {
                                    class: "icon-[line-md--image-twotone] size-5",
                                    "aria-hidden": "true",
                                }
                            }
                        }
                    }
                    p { class: "validator-hint",
                        if can_scan && can_upload {
                            "Paste a link, scan from camera, or upload a QR image"
                        } else if can_scan {
                            "Paste a link or scan from camera"
                        } else if can_upload {
                            "Paste a link or upload a QR image"
                        } else {
                            "Paste a pairing link from your other device"
                        }
                    }
                    div {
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
                            oninput: move |ev| pin_input.set(ev.value()),
                        }
                        p { class: "validator-hint",
                            "Temporary pairing PIN (6 digits) from the other device, not your login PIN"
                        }
                    }
                    div {
                        input {
                            r#type: "password",
                            class: "input input-sm validator w-full",
                            placeholder: "Account password",
                            autocomplete: "current-password",
                            required: true,
                            minlength: 8,
                            maxlength: 256,
                            value: password_input,
                            oninput: move |ev| password_input.set(ev.value()),
                        }
                        p { class: "validator-hint", "Your existing account password" }
                    }
                    button {
                        class: "btn btn-sm btn-primary w-full",
                        disabled: !pair_valid() || loading(),
                        onclick: on_pair,
                        if loading() {
                            "Pairing…"
                        } else {
                            "Pair & Login"
                        }
                    }
                }
                div { class: "text-center", "aria-live": "polite",
                    if let Some(err) = &*error.read() {
                        span { class: "text-error", "{err}" }
                    }
                }
                OrDividerLink { href: "/login", label: "Back to login" }
            }
        }
    }
}

/// Catch-all for the auth pairing route.
#[component]
pub fn PairingCatchAll(route: Vec<String>) -> Element {
    rsx! {
        Pairing {}
    }
}
