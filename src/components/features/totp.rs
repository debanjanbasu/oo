//! TOTP (Time-based One-Time Password) page.

use std::{mem, str::FromStr};

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::{CenteredPage, QrScannerOverlay},
    helpers::{
        async_utils::sleep_ms,
        qr_scanner,
        sync::store_trait::{DhtSyncable, Mergeable},
    },
    models::{
        totp::{TotpTokenData, TotpTokenList},
        user,
    },
    veilid::dht_sync,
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
    let mut display_values: Signal<Vec<(String, u64)>> = use_signal(Vec::new);
    let mut show_scanner = use_signal(|| false);
    let can_scan = qr_scanner::can_scan();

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
            if let Ok(mut list) = TotpTokenList::load_local(username.as_bytes()).await {
                // Background pull from DHT
                let dht_info = USER.read().as_ref().map(|u| {
                    (u.dht_key_arc(), u.keypair.clone())
                });

                if let Some((dht_key_str, keypair)) = dht_info
                    && !dht_key_str.is_empty()
                    && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
                    && let Some(secret) = user::dht_secret_for_username(&username).await
                    && let Some(ref kp) = keypair
                    && let Ok(child_key) = dht_sync::resolve_child_key_for::<TotpTokenList>(dht_key, &secret, kp).await
                    && let Ok(remote_list) = TotpTokenList::load_from_dht(child_key, &secret).await
                {
                    list.merge(&remote_list);
                    if let Err(e) = list.save_local(username.as_bytes()).await {
                        dioxus::logger::tracing::warn!("Failed to save merged TOTP list: {e}");
                    }
                }
                let count = list.tokens.len();
                token_data.set(mem::take(&mut list.tokens));
                display_values.set(vec![("------".to_string(), u64::MAX); count]);
            }
        }
    });

    // Background loop to calculate codes and remaining time (only updates display_values)
    use_future(move || async move {
        loop {
            let updated = {
                let tokens: Vec<_> = token_data.read().clone();
                tokens.iter().map(|token| {
                    let code = token.calculate_token().unwrap_or_else(|_| "ERR".to_string());
                    let remaining = token.seconds_remaining();
                    (code, remaining)
                }).collect::<Vec<_>>()
            };
            display_values.set(updated);
            sleep_ms(COUNTDOWN_UPDATE_INTERVAL_MS).await;
        }
    });

    let add_token = move |uri: String| {
        let username = username();
        async move {
            let mut list = TotpTokenList::load_local(username.as_bytes()).await.unwrap_or_default();
            let data = list.add_from_uri(&uri).map_err(|e| e.to_string())?;
            list.persist_and_sync(&username).await.map_err(|e| e.to_string())?;

            // Refresh local state
            token_data.write().push(data);
            display_values.write().push(("------".to_string(), u64::MAX));
            Ok::<(), String>(())
        }
    };

    let remove_token = move |idx: usize| {
        let username = username();
        async move {
            let mut list = TotpTokenList::load_local(username.as_bytes()).await.unwrap_or_default();
            let Some(token) = token_data.read().get(idx).cloned() else {
                return;
            };
            if list.remove_token(&token.issuer, &token.account_name) {
                if let Err(e) = list.persist_and_sync(&username).await {
                    dioxus::logger::tracing::warn!("Failed to sync TOTP removal: {e}");
                }
                let issuer = token.issuer.clone();
                let account = token.account_name.clone();
                token_data.write().retain(|t| !(t.issuer == issuer && t.account_name == account));
                // Rebuild display_values to match new token_data length
                let new_len = token_data.read().len();
                display_values.set(vec![("------".to_string(), u64::MAX); new_len]);
            }
        }
    };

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
                        
                        div { class: "join w-full",
                            input {
                                r#type: "text",
                                class: "input input-sm join-item w-full",
                                placeholder: "Paste otpauth:// URI or scan QR code",
                                value: scanned_uri,
                                oninput: move |ev| scanned_uri.set(ev.value()),
                            }
                            if can_scan || qr_scanner::can_decode_image_file() {
                                button {
                                    class: "btn btn-secondary btn-sm join-item",
                                    onclick: move |_| {
                                        show_scanner.set(true);
                                    },
                                    span { class: "icon-[heroicons--qr-code] size-4" }
                                }
                            }
                        }

                        if *show_scanner.read() {
                            QrScannerOverlay {
                                on_result: move |uri: String| {
                                    show_scanner.set(false);
                                    if !uri.is_empty() {
                                        scanned_uri.set(uri);
                                    }
                                }
                            }
                        }

button {
class: "btn btn-secondary btn-sm w-full",
                            disabled: scanned_uri().is_empty(),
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
                        let tokens: Vec<_> = token_data.read().clone();
                        let values: Vec<_> = display_values.read().clone();
                        rsx! {
                            {tokens.iter().enumerate().map(|(idx, token)| {
                                let (code, seconds_remaining) = values.get(idx).cloned().unwrap_or_else(|| ("------".to_string(), u64::MAX));
                                rsx! {
                                    TokenCard {
                                        token: token.clone(),
                                        code,
                                        seconds_remaining,
                                        on_remove: move |()| {
                                            spawn(async move {
                                                remove_token(idx).await;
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
    let percentage = if token.period > 0 { display_remaining * 100 / u64::from(token.period) } else { 0 };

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
                        span { class: "icon-[heroicons--trash] size-4" }
                    }
                }

                div { class: "mt-3",
                    div { class: "text-base font-mono font-bold tracking-wider text-center my-2",
                        "{code}"
                    }

                    div { class: "w-full bg-base-200 rounded-full h-2",
                        div {
                            class: "bg-primary h-2 rounded-full",
                            style: "width: {percentage}%",
                        }
                    }
                    div { class: "flex justify-between text-[10px] mt-1 opacity-50",
                        span { "{display_remaining}s remaining" }
                        span { "{token.period}s cycle" }
                    }
                }
            }
        }
    }
}
