//! TOTP (Time-based One-Time Password) page.

use std::{mem, str::FromStr};

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::{CenteredPage, QrAcquireButtons},
    helpers::{
        async_utils::sleep_ms,
        share,
        spawn,
        sync::store_trait::{DhtSyncable, Mergeable},
        validation::totp::validate_totp_uri,
    },
    models::{
        totp::{TotpTokenData, TotpTokenList},
        user,
    },
    identity::record as identity_record,
    USER,
};

/// Countdown updates every second for smooth UI display.
const COUNTDOWN_UPDATE_INTERVAL_MS: u64 = 1000;

/// Auto-dismiss success toast after this many milliseconds.
const TOAST_AUTO_DISMISS_MS: u64 = 3000;

/// TOTP management page.
#[component]
pub fn Totp() -> Element {
    let mut scanned_uri = use_signal(String::new);
    let mut error_message = use_signal(|| None::<String>);
    let mut success_message = use_signal(|| None::<String>);
    let mut token_data: Signal<Vec<TotpTokenData>> = use_signal(Vec::new);
    let mut tick = use_signal(|| 0u64);

    use_resource(move || async move {
        loop {
            sleep_ms(COUNTDOWN_UPDATE_INTERVAL_MS).await;
            tick.with_mut(|t| *t = t.wrapping_add(1));
        }
    });

    // Cache username once for the component
    let username = use_memo(move || {
        USER.read()
            .as_ref()
            .map(|u| u.username().to_string())
            .unwrap_or_default()
    });

    // Load tokens initially
    use_resource(move || {
        let username = username();
        async move {
            let mut list = TotpTokenList::load_local(username.as_bytes()).await?;

            // Background pull from DHT
            let dht_info = USER.read().as_ref().map(|u| {
                (u.dht_key_arc(), u.runtime.keypair.clone())
            });

            if let Some((dht_key_str, keypair)) = dht_info
                && !dht_key_str.is_empty()
                && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
                && let Some(secret) = user::dht_secret_for_username(&username).await
                && let Some(ref kp) = keypair
                && let Ok(child_key) = identity_record::resolve_child_key_for::<TotpTokenList>(dht_key, &secret, kp).await
                && let Ok(remote_list) = TotpTokenList::load_from_dht(child_key, &secret).await
            {
                list.merge(&remote_list);
                list.save_local(username.as_bytes()).await?;
            }
            token_data.set(mem::take(&mut list.tokens));
            Ok::<(), anyhow::Error>(())
        }
    });

    let add_token = move |uri: String| {
        let username = username();
        async move {
            let mut list = TotpTokenList::load_local(username.as_bytes()).await.unwrap_or_default();
            let data = list.add_from_uri(&uri).map_err(|e| e.to_string())?;
            list.persist_and_sync(&username).await.map_err(|e| e.to_string())?;

            token_data.write().push(data);
            Ok::<(), String>(())
        }
    };

    let remove_token = move |idx: usize| {
        let username = username();
        async move {
            let mut list = TotpTokenList::load_local(username.as_bytes()).await?;
            let Some((issuer, account_name)) = token_data
                .read()
                .get(idx)
                .map(|token| (token.issuer.clone(), token.account_name.clone()))
            else {
                return Ok(());
            };
            if list.remove_token(&issuer, &account_name) {
                list.persist_and_sync(&username).await?;
                token_data.write().retain(|token| !(token.issuer == issuer && token.account_name == account_name));
            }
            Ok::<(), anyhow::Error>(())
        }
    };

    // Validation memo - only enable button when URI is valid
    let uri_is_valid = use_memo(move || {
        let uri = scanned_uri.read();
        !uri.is_empty() && validate_totp_uri(&uri)
    });

    rsx! {
      CenteredPage {
        div { class: "w-full max-w-md text-xs",
          h1 { class: "text-base font-bold text-center mb-6", "Authenticator" }

          // Add token form
          div { class: "card bg-base-200 mb-6 shadow-sm",
            div { class: "card-body p-4 gap-4",
              if let Some(ref err) = *error_message.read() {
                div { class: "alert alert-error text-xs p-2", "{err}" }
              }
              if let Some(ref msg) = *success_message.read() {
                div { class: "alert alert-success text-xs p-2", "{msg}" }
              }

        div {
            class: if scanned_uri.read().is_empty() || uri_is_valid() { "join w-full" } else { "join w-full validator-error" },
                input {
                  r#type: "text",
                  class: "input input-sm validator join-item w-full",
                  placeholder: "Paste otpauth:// URI, scan QR, or upload QR image",
                  value: scanned_uri,
                  oninput: move |ev| {
                    scanned_uri.set(ev.value());
                    error_message.set(None);
                  },
                }
                QrAcquireButtons {
                  on_result: move |uri: String| {
                    scanned_uri.set(uri);
                    error_message.set(None);
                  },
                  scan_aria_label: "Scan TOTP QR code",
                  upload_aria_label: "Upload TOTP QR image",
                }
              }
              if !scanned_uri.read().is_empty() && !uri_is_valid() {
                p { class: "validator-hint text-error",
                  "Invalid TOTP URI format. Must be otpauth://totp/ with a secret parameter."
                }
              } else {
                p { class: "validator-hint",
                  "Paste a URI, scan a QR code, or upload a QR image"
                }
              }

              button {
                class: "btn btn-secondary btn-sm w-full",
                disabled: !uri_is_valid(),
                onclick: move |_| {
                  let uri = scanned_uri();
                  spawn(async move {
                    if let Err(e) = add_token(uri).await {
                      error_message.set(Some(e));
                    } else {
                      scanned_uri.set(String::new());
                      error_message.set(None);
                      success_message.set(Some("Token added successfully!".to_string()));
                      spawn(async move {
                        sleep_ms(TOAST_AUTO_DISMISS_MS).await;
                        success_message.set(None);
                      });
                    }
                  });
                },
                "Add Token"
              }
            }
          }

		if token_data.read().is_empty() {
			div { class: "text-center py-8 text-base-content/50",
				p { "No TOTP tokens added yet." }
				p { class: "text-sm mt-2", "Scan a QR code to get started." }
			}
		} else {
			div { class: "space-y-4",
				h2 { class: "text-sm font-semibold", "Your Tokens" }
                div { class: "space-y-3",
                    {
                        let _ = tick(); // Subscribe to tick for re-renders
                        let tokens = token_data.read();
                        rsx! {
                            {tokens.iter().enumerate().map(|(idx, token)| {
                                let code = token.calculate_token()?;
                                let seconds_remaining = token.seconds_remaining();
                                rsx! {
                                    TokenCard {
                                        token: token.clone(),
                                        code,
                                        seconds_remaining,
                                        on_remove: move |()| {
                                            spawn(async move {
                                                if let Err(e) = remove_token(idx).await {
                                                    dioxus::core::throw_error(e);
                                                }
                                            });
                                        },
                                    }
                                }
                            })}
                        }
                    }
                }
			}
		}
            }
        }
    }
}

#[component]
fn TokenCard(
    token: TotpTokenData,
    code: String,
    seconds_remaining: u64,
    on_remove: EventHandler<()>,
) -> Element {
    // Handle initial u64::MAX state - show as 0% until first update
    let display_remaining = if seconds_remaining == u64::MAX { 0 } else { seconds_remaining };

    rsx! {
        div { class: "card bg-base-100 shadow",
            div { class: "card-body p-4",
                div { class: "flex justify-between items-start",
                    div {
                        h3 { class: "font-bold", "{token.issuer}" }
                        p { class: "text-sm opacity-70", "{token.account_name}" }
                    }
                    button {
                        class: "btn btn-ghost btn-sm btn-circle",
                        onclick: move |_| on_remove.call(()),
                        span { class: "icon-[heroicons--trash]" }
                    }
                }

                div { class: "mt-3",
                    button {
                        class: "btn btn-ghost w-full gap-2",
                        "aria-label": "Copy code",
                        onclick: move |_| {
                            let code = code.clone();
                            spawn(async move {
                                share::copy_to_clipboard(&code).await;
                            });
                        },
                        span { class: "text-base font-mono font-bold tracking-wider",
                            "{code}"
                        }
                        span { class: "icon-[heroicons--clipboard-document]" }
                    }

                    progress {
                        class: "progress progress-primary w-full",
                        value: "{display_remaining}",
                        max: "{token.period}",
                    }
                    div { class: "flex justify-between items-center text-[10px] mt-1 opacity-50",
                        div { class: "countdown",
                            span { style: "--value:{display_remaining};" }
                        }
                        span { "s remaining" }
                        span { "{token.period}s cycle" }
                    }
                }
            }
        }
    }
}
