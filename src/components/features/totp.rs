//! TOTP (Time-based One-Time Password) page.

use std::str::FromStr;

use dioxus::prelude::{spawn as dioxus_spawn, *};
use veilid_core::RecordKey;

use crate::{
    components::shared::CenteredPage,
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
    let mut tokens = use_signal(Vec::new);
    let can_scan = qr_scanner::can_scan();

    let username = USER.read().as_ref().map(|u| u.username().to_string()).unwrap_or_default();

    // Load tokens initially
    use_resource(move || {
        let username = username.clone();
        async move {
            if let Ok(mut list) = TotpTokenList::load_local(username.as_bytes()).await {
                // Background pull from DHT
                if let Some(user_guard) = USER.read().as_ref()
                    && !user_guard.dht_key().is_empty()
                    && let Ok(dht_key) = RecordKey::from_str(user_guard.dht_key())
                    && let Some(secret) = user::dht_secret_for_username(&username).await
                    && let Some(ref kp) = user_guard.keypair
                    && let Ok(child_key) = dht_sync::resolve_child_key_for::<TotpTokenList>(dht_key, &secret, kp).await
                    && let Ok(remote_list) = TotpTokenList::load_from_dht(child_key, &secret).await
                {
                    list.merge(&remote_list);
                    let _ = list.save_local(username.as_bytes()).await;
                }
                tokens.set(list.tokens.iter().map(|t| (t.clone(), "------".to_string(), u64::MAX)).collect());
            }
        }
    });

    // Background loop to calculate codes and remaining time
    use_future(move || async move {
        loop {
            let current_tokens = tokens.peek().iter().map(|(t, _, _)| t.clone()).collect::<Vec<_>>();
            let mut updated = Vec::with_capacity(current_tokens.len());
            
            for token in current_tokens {
                let code = token.calculate_token().unwrap_or_else(|_| "ERR".to_string());
                let remaining = token.seconds_remaining();
                updated.push((token, code, remaining));
            }
            
            tokens.set(updated);
            sleep_ms(COUNTDOWN_UPDATE_INTERVAL_MS).await;
        }
    });

    let add_token = move |uri: String| async move {
        let username = USER.read().as_ref().map(|u| u.username().to_string()).unwrap_or_default();
        let mut list = TotpTokenList::load_local(username.as_bytes()).await.unwrap_or_default();
        let data = list.add_from_uri(&uri).map_err(|e| e.to_string())?;
        list.persist_and_sync(&username).await.map_err(|e| e.to_string())?;
        
        // Refresh local state
        let mut current = tokens.read().clone();
        current.push((data, "------".to_string(), u64::MAX));
        tokens.set(current);
        Ok::<(), String>(())
    };

    let remove_token = move |issuer: String, account: String| async move {
        let username = USER.read().as_ref().map(|u| u.username().to_string()).unwrap_or_default();
        let mut list = TotpTokenList::load_local(username.as_bytes()).await.unwrap_or_default();
        if list.remove_token(&issuer, &account) {
            let _ = list.persist_and_sync(&username).await;
            
            // Refresh local state
            let updated = tokens.read().iter()
                .filter(|(t, _, _)| t.issuer != issuer || t.account_name != account)
                .cloned()
                .collect();
            tokens.set(updated);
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
                        
                        div { class: "join w-full",
                            input {
                                r#type: "text",
                                class: "input input-sm join-item w-full",
                                placeholder: "Paste otpauth:// URI or scan QR code",
                                value: scanned_uri,
                                oninput: move |ev| scanned_uri.set(ev.value()),
                            }
                            if can_scan {
                                button {
                                    class: "btn btn-secondary btn-sm join-item",
                                    onclick: move |_| {
                                        dioxus_spawn(async move {
                                            let result = qr_scanner::scan_async().await;
                                            if !result.is_empty() {
                                                scanned_uri.set(result);
                                            }
                                        });
                                    },
                                    span { class: "icon-[heroicons--qr-code] size-4" }
                                }
                            }
                        }

                        button {
                            class: "btn btn-primary btn-sm w-full",
                            disabled: scanned_uri().is_empty(),
                            onclick: move |_| {
                                let uri = scanned_uri();
                                dioxus_spawn(async move {
                                    if let Err(e) = add_token(uri).await {
                                        error_message.set(Some(e));
                                    } else {
                                        scanned_uri.set(String::new());
                                        error_message.set(Some("Token added successfully!".to_string()));
                                        dioxus_spawn(async move {
                                            sleep_ms(TOAST_AUTO_DISMISS_MS).await;
                                            if error_message() == Some("Token added successfully!".to_string()) {
                                                error_message.set(None);
                                            }
                                        });
                                    }
                                });
                            },
                            "Add Token"
                        }
                    }
                }

                if tokens.read().is_empty() {
                    div { class: "text-center py-8 text-base-content/50",
                        p { "No TOTP tokens added yet." }
                        p { class: "text-sm mt-2", "Scan a QR code to get started." }
                    }
                } else {
                    div { class: "space-y-4",
                        h2 { class: "text-sm font-semibold", "Your Tokens" }
                        div { class: "space-y-3",
                            for (token , code , seconds_remaining) in tokens.read().clone() {
                                {
                                    let issuer = token.issuer.clone();
                                    let account_name = token.account_name.clone();
                                    rsx! {
                                        TokenCard {
                                            token: token.clone(),
                                            code: code.clone(),
                                            seconds_remaining,
                                            on_remove: move |()| {
                                                let issuer = issuer.clone();
                                                let account_name = account_name.clone();
                                                dioxus_spawn(async move {
                                                    let _ = remove_token(issuer, account_name).await;
                                                });
                                            },
                                        }
                                    }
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
    let percentage = display_remaining * 100 / u64::from(token.period);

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
