//! Device pairing UI.
//!
//! - **Share** (logged in): generates a QR code + pairing PIN.
//! - **Pair** (not logged in): scan/paste data, enter PIN + password.

use crate::{
    components::shared::{CenteredPage, OrDividerLink},
    helpers::{
        async_utils::sleep_ms,
        auth::admit_user,
        deep_link,
        pairing::{decrypt_pairing_payload, generate_pairing_payload, parse_pairing_url, PAIRING_TTL_SECS},
        qr::{render_png, render_svg},
        qr_scanner,
        share,
    },
    models::user,
    USER,
};
use anyhow::{Context, anyhow};
use dioxus::prelude::*;
use std::str::FromStr;
use veilid_core::RecordKey;

/// Generated pairing payload ready to share with the other device.
///
/// Contains the QR code in two formats (SVG for display, PNG for download),
/// the 6-digit pairing PIN, and the deep link URL.
struct ShareData {
    svg: String,
    pin: String,
    link: String,
    png: Vec<u8>,
}

/// Pairing page shown in the auth flow for new-device login,
/// or from the account page on an existing device.
#[component]
pub fn Pairing() -> Element {
    // Share mode: QR code + pairing PIN once generated
    let mut share_data = use_signal(|| None::<ShareData>);
    let mut share_password = use_signal(String::new);
    let mut share_pw_error = use_signal(|| false);
    let mut remaining_secs = use_signal(|| 0u64);
    let mut generation = use_signal(|| 0u32);

    // Pair mode form inputs
    let mut payload_input = use_signal(String::new);
    let mut pin_input = use_signal(String::new);
    let mut password_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<String>);
    let can_scan = qr_scanner::can_scan();
    let can_upload = qr_scanner::can_decode_image_file();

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

    // Auto-generate pairing code when share password is valid.
    use_effect(move || {
        let pw = share_password();
        if USER.read().is_some() && pw.len() >= 8 && share_data.read().is_none() {
            spawn(async move {
                if let Err(e) = async {
                    let user_ref = USER.read();
                    let current_user = user_ref.as_ref().context("Not logged in")?;
                    let dht_key_str = current_user.dht_key();
                    anyhow::ensure!(!dht_key_str.is_empty(), "No DHT identity — complete onboarding first");
                    let dht_key = RecordKey::from_str(dht_key_str)
                        .map_err(|_| anyhow!("Invalid DHT key"))?;
                    let keypair = current_user
                        .keypair
                        .clone()
                        .context("Keypair not decrypted")?;
                    let username = current_user.username().to_string();
                    drop(user_ref);
                    if !user::verify_password(&username, &pw).await? {
                        share_pw_error.set(true);
                        return Ok::<(), anyhow::Error>(());
                    }
                    share_pw_error.set(false);
                    let (payload, pin) = generate_pairing_payload(&dht_key, &keypair, &pw).await?;
                    let (svg, png) = (render_svg(&payload)?, render_png(&payload, 8)?);
                    share_data.set(Some(ShareData {
                        svg,
                        pin,
                        link: format!("oo://pair?data={payload}"),
                        png,
                    }));
                    remaining_secs.set(PAIRING_TTL_SECS);
                    let g = *generation.peek();
                    generation.set(g.wrapping_add(1));
                    Ok::<(), anyhow::Error>(())
                }
                .await
                {
                    dioxus::core::throw_error(e);
                }
            });
        }
    });

    // Countdown timer — runs every second to update remaining_secs signal
    use_future(move || async move {
        loop {
            let secs = remaining_secs();
            if secs > 0 {
                let new_secs = secs.saturating_sub(1);
                remaining_secs.set(new_secs);
                if new_secs == 0 {
                    share_data.set(None);
                }
            }
            sleep_ms(1000).await;
        }
    });

    let pair_valid = use_memo(move || {
        !payload_input.read().is_empty()
            && pin_input.read().len() == 6
            && password_input.read().len() >= 8
    });

    let mut pair_error = use_signal(|| None::<String>);

    // Auto-pair logic: triggers once everything is valid.
    use_effect(move || {
        if !pair_valid() {
            pair_error.set(None);
            return;
        }
        let payload = payload_input();
        let pin = pin_input();
        let password = password_input();
        spawn(async move {
            if payload != *payload_input.peek() || pin != *pin_input.peek() || password != *password_input.peek() {
                return;
            }
            if let Err(e) = async {
                let data = parse_pairing_url(&payload)
                    .map(String::from)
                    .unwrap_or(payload);
                let (dht_key, keypair) = decrypt_pairing_payload(&data, &pin, &password).await?;
                let user = user::new_device_login(dht_key, keypair, &password, true).await?;
                admit_user(user).await;
                Ok::<(), anyhow::Error>(())
            }
            .await
            {
                pair_error.set(Some(e.to_string()));
            }
        });
    });

    let is_logged_in = USER.read().is_some();

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-md gap-2 text-xs",
                if is_logged_in {
                    if let Some(ref sd) = *share_data.read() {
                        div {
                            key: "{generation}",
                            class: "flex flex-col items-center gap-2 motion-preset-fade-md",
                            div {
                                class: "w-full max-w-48 cursor-pointer",
                                "aria-label": "Download QR image",
                                onclick: {
                                    let png = sd.png.clone();
                                    move |_| share::download_bytes(&png, "oo-pairing.png", "image/png")
                                },
                                div {
                                    class: "[&>svg]:w-full [&>svg]:h-auto",
                                    dangerous_inner_html: "{sd.svg}",
                                }
                            }
                            div { class: "flex items-center justify-center gap-3",
                                div {
                                    class: "radial-progress text-xs",
                                    style: "--value:{remaining_secs() * 100 / PAIRING_TTL_SECS}; --size:2.5rem; --thickness:4px;",
                                    role: "progressbar",
                                    "{remaining_secs() / 60}:{remaining_secs() % 60:02}"
                                }
                                p { class: "tracking-widest font-bold",
                                    "{sd.pin}"
                                }
                            }
                            div { class: "flex justify-center gap-2",
                                button {
                                    class: "btn btn-sm btn-ghost",
                                    "aria-label": "Share QR image",
                                    onclick: {
                                        let svg = sd.svg.clone();
                                        move |_| {
                                            let svg = svg.clone();
                                            async move { share::share_image_svg(&svg, "oo-pairing.svg").await; }
                                        }
                                    },
                                    span { class: "icon-[heroicons--photo] size-4" }
                                    "Image"
                                }
                                button {
                                    class: "btn btn-sm btn-ghost",
                                    "aria-label": "Share pairing link",
                                    onclick: {
                                        let link = sd.link.clone();
                                        move |_| {
                                            let link = link.clone();
                                            async move { share::share_text(&link).await; }
                                        }
                                    },
                                    span { class: "icon-[heroicons--link] size-4" }
                                    "Link"
                                }
                            }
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
                                if share_pw_error() {
                                    span { class: "text-error", "Incorrect password" }
                                } else {
                                    "Required to encrypt pairing payload"
                                }
                            }
                        }
                    }
                } else {
                    div {
                        class: if scan_error.read().is_some() { "join w-full validator-error" } else { "join w-full" },
                        input {
                            r#type: "text",
                            class: "input input-sm validator join-item w-full",
                            placeholder: "Pairing data or oo:// link",
                            required: true,
                            value: payload_input,
                            oninput: move |ev| {
                                scan_error.set(None);
                                payload_input.set(ev.value());
                            },
                        }
                        if can_scan {
                            button {
                                class: "btn btn-secondary btn-sm btn-square join-item",
                                "aria-label": "Scan QR from camera",
                                onclick: move |_| async move {
                                    scan_error.set(None);
                                    let result = qr_scanner::scan_async().await;
                                    if result.is_empty() {
                                        scan_error.set(Some("No QR code detected".to_string()));
                                        return;
                                    }
                                    payload_input.set(
                                        parse_pairing_url(&result)
                                            .map(String::from)
                                            .unwrap_or(result),
                                    );
                                },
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
                                onclick: move |_| async move {
                                    scan_error.set(None);
                                    let result = qr_scanner::decode_image_file().await;
                                    if result.is_empty() {
                                        scan_error.set(Some("No QR code found in the selected image".to_string()));
                                        return;
                                    }
                                    payload_input.set(
                                        parse_pairing_url(&result)
                                            .map(String::from)
                                            .unwrap_or(result),
                                    );
                                },
                                span {
                                    class: "icon-[line-md--image-twotone] size-5",
                                    "aria-hidden": "true",
                                }
                            }
                        }
                    }
                    if let Some(err) = scan_error() {
                        div { class: "text-error text-xs", "aria-live": "polite", "{err}" }
                    } else {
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
                    if let Some(err) = pair_error() {
                        div { class: "text-center text-error", "{err}" }
                    }
                }
                if is_logged_in {
                    OrDividerLink { href: "/account", label: "Back to account" }
                } else {
                    OrDividerLink { href: "/login", label: "Back to login" }
                }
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
