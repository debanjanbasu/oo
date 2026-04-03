//! Device pairing UI.
//!
//! - **Share** (logged in): generates a QR code + pairing PIN.
//! - **Pair** (not logged in): scan/paste data, enter PIN + password.

use crate::{
    components::shared::{CenteredPage, OrDividerLink, QrAcquireButtons, QrShareCard},
    helpers::{
        auth::admit_user,
        async_utils::sleep_ms,
        deep_link,
        hooks::use_countdown,
        pairing::{
            decrypt_pairing_payload, extract_pairing_payload, generate_pairing_payload,
            parse_pairing_url, PAIRING_TTL_SECS,
        },
        qr::ShareableQrData,
        share::{self, pairing_share_url},
        validation::pairing::{validate_pairing_password, validate_pairing_payload, validate_pairing_pin},
    },
    models::user,
    USER,
};
use anyhow::{Context, anyhow};
use dioxus::prelude::*;
use std::{borrow::Cow, str::FromStr};
use veilid_core::RecordKey;

/// Generated pairing payload ready to share with the other device.
#[derive(Clone)]
struct PairingShare {
    qr: ShareableQrData,
    pin: String,
    payload: String,
    deep_link: String,
    landing_url: String,
}

/// Pairing page shown in the auth flow for new-device login,
/// or from the account page on an existing device.
#[component]
pub fn Pairing() -> Element {
    // Share mode: QR code + pairing PIN once generated
    let mut share_data = use_signal(|| None::<PairingShare>);
    let mut share_password = use_signal(String::new);
    let mut share_pw_error = use_signal(|| false);
    let mut share_gen_error = use_signal(|| None::<String>);
    let mut remaining_secs = use_countdown(0);
    let mut is_generating = use_signal(|| false);
    let mut last_share_attempt = use_signal(|| None::<String>);

    // Clear share data when countdown expires
    use_effect(move || {
        if remaining_secs() == 0 {
            share_data.set(None);
            share_password.set(String::new());
            last_share_attempt.set(None);
        }
    });
    let mut generation = use_signal(|| 0u32);

    // Pair mode form inputs
    let mut payload_input = use_signal(String::new);
    let mut pin_input = use_signal(String::new);
    let mut password_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<Cow<'static, str>>);

    use_resource(move || async move {
        let pending = deep_link::pending_url();
        if pending.is_empty() {
            return;
        }
        payload_input.set(
            parse_pairing_url(&pending).unwrap_or(&pending).to_owned()
        );
    });

    // Auto-generate pairing code when share password is valid.
    use_effect(move || {
        let pw = share_password();
        if USER.read().is_none() || pw.len() < 8 || share_data.read().is_some() || is_generating() {
            return;
        }
        if last_share_attempt.read().as_ref() == Some(&pw) {
            return;
        }
        is_generating.set(true);
        last_share_attempt.set(Some(pw.clone()));
        
        spawn(async move {
            sleep_ms(250).await;
            if share_password.peek().as_str() != pw || share_data.peek().is_some() {
                is_generating.set(false);
                return;
            }
            
            let result = async {
                let (dht_key, kp, username) = {
                    let user_guard = USER.read();
                    let current_user = user_guard.as_ref().context("Not logged in")?;
                    let dht_key_str = current_user.dht_key();
                    anyhow::ensure!(!dht_key_str.is_empty(), "No DHT identity — complete onboarding first");
                    let dht_key = RecordKey::from_str(dht_key_str).map_err(|_| anyhow!("Invalid DHT key"))?;
                    let kp = current_user.runtime.keypair.as_ref().context("Keypair not decrypted")?.clone();
                    (dht_key, kp, current_user.username().to_owned())
                }; // Guard drops here safely

                if !user::verify_password(&username, &pw).await? {
                    return Ok::<bool, anyhow::Error>(false);
                }
                
                let (payload, pin) = generate_pairing_payload(&dht_key, &kp, &pw).await?;
                let deep_link = share::pairing_deep_link(&payload);
                let landing_url = pairing_share_url(&payload);
                let qr = ShareableQrData::generate(&payload, landing_url.clone()).await?;
                share_data.set(Some(PairingShare {
                    qr,
                    pin,
                    payload,
                    deep_link,
                    landing_url,
                }));
                remaining_secs.set(PAIRING_TTL_SECS);
                generation.with_mut(|g| *g = g.wrapping_add(1));
                Ok::<bool, anyhow::Error>(true)
            }.await;

            match result {
                Ok(false) => share_pw_error.set(true),
                Ok(true) => share_pw_error.set(false),
                Err(e) => share_gen_error.set(Some(e.to_string())),
            }
            is_generating.set(false);
        });
    });

    // Field-level validation for granular error display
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

    // Overall form validity - only true when all fields are valid AND non-empty
    let pair_valid = use_memo(move || {
        validate_pairing_payload(&payload_input.read())
            && validate_pairing_pin(&pin_input.read())
            && validate_pairing_password(&password_input.read())
    });

    let mut pair_error = use_signal(|| None::<Cow<'static, str>>);
    let mut is_pairing = use_signal(|| false);
    let mut last_pair_attempt = use_signal(|| None::<(String, String, String)>);

    // Auto-pair logic: triggers once everything is valid.
    use_effect(move || {
        if !pair_valid() {
            pair_error.set(None);
            last_pair_attempt.set(None);
            return;
        }
        let payload = payload_input();
        let pin = pin_input();
        let password = password_input();
        let attempt = (payload.clone(), pin.clone(), password.clone());
        if is_pairing() || last_pair_attempt.read().as_ref() == Some(&attempt) {
            return;
        }
        is_pairing.set(true);
        last_pair_attempt.set(Some(attempt));
        spawn(async move {
            sleep_ms(250).await;
            if payload != *payload_input.peek() || pin != *pin_input.peek() || password != *password_input.peek() {
                is_pairing.set(false);
                return;
            }
            if let Err(e) = async {
                let data = extract_pairing_payload(&payload).unwrap_or(&payload);
                let (dht_key, keypair) = decrypt_pairing_payload(data, &pin, &password).await?;
                let user = user::new_device_login(dht_key, keypair, &password, true).await?;
                admit_user(user).await;
                Ok::<(), anyhow::Error>(())
            }
            .await
            {
                pair_error.set(Some(e.to_string().into()));
            }
            is_pairing.set(false);
        });
    });

    let is_logged_in = use_memo(move || USER.read().is_some());

    rsx! {
        CenteredPage {
            fieldset { class: "fieldset w-full max-w-md gap-2 text-xs",
                if is_logged_in() {
                    if let Some(sd) = share_data.read().clone() {
                        QrShareCard {
                            key: "{generation}",
                            title: "Pairing QR",
                            description: "Share this QR with your other device to log in.",
                            svg: sd.qr.svg,
                            png: sd.qr.png,
                            link: sd.qr.link,
                            copy_text: Some(sd.deep_link.clone()),
                            share_text: Some({
                                let share_bundle = share::ShareBundle {
                                    title: Some("Pairing details".to_string()),
                                    pin: Some(sd.pin.clone()),
                                    deep_link: Some(sd.deep_link.clone()),
                                    landing_url: Some(sd.landing_url.clone()),
                                    raw_payload: Some(sd.payload.clone()),
                                    remaining_secs: Some(remaining_secs()),
                                    ..share::ShareBundle::default()
                                };
                                share_bundle.to_multiline_text()
                            }),
                            share_title: Some("Pairing QR".to_string()),
                            image_filename: "oo-pairing.svg",
                            download_filename: "oo-pairing.png",
                            details: rsx! {
                                div { class: "flex items-center justify-center gap-3",
                                    p { class: "tracking-widest font-bold", "{sd.pin}" }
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
    } else {
        div {
            class: if !payload_valid() && !payload_input.read().is_empty() { "pair-scan-controls join w-full validator-error" } else { "pair-scan-controls join w-full" },
        input {
          r#type: "text",
          class: "input input-sm validator join-item w-full",
          placeholder: "Pairing data or oo:// link",
          required: true,
          value: payload_input,
          oninput: move |ev| {
            scan_error.set(None);
            pair_error.set(None);
            last_pair_attempt.set(None);
            payload_input.set(ev.value());
          },
        }
        QrAcquireButtons {
          on_result: move |result: String| {
            scan_error.set(None);
            pair_error.set(None);
            last_pair_attempt.set(None);
            payload_input.set(parse_pairing_url(&result).unwrap_or(&result).to_owned());
          },
          scan_aria_label: "Scan pairing QR code",
          upload_aria_label: "Upload pairing QR image",
        }
      }
      if let Some(err) = scan_error() {
        div { class: "text-error text-xs", "aria-live": "polite", "{err}" }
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
            pin_input.set(ev.value());
            pair_error.set(None);
            last_pair_attempt.set(None);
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
            password_input.set(ev.value());
            pair_error.set(None);
            last_pair_attempt.set(None);
          },
        }
        if !password_valid() && !password_input.read().is_empty() {
            p { class: "validator-hint text-error", "Password must be at least 8 characters" }
        } else {
            p { class: "validator-hint", "Your existing account password" }
        }
      }
      
      if let Some(err) = pair_error() {
        div { class: "text-center text-error", "{err}" }
      }
    }
                if is_logged_in() {
                      OrDividerLink { href: "/account", label: "Back to account" }
                  } else {
                      OrDividerLink { href: "/", label: "Back to login" }
                  }
              }
          }

      
      }
  }
