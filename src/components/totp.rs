//! TOTP (Time-based One-Time Password) page.

use std::str::FromStr;

use dioxus::logger::tracing::warn;
use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::CenteredPage,
    helpers::{
        async_utils::sleep_ms,
        automerge::reconcile_to_automerge,
        execution_context::Priority,
        qr_scanner,
        timing::get_timer,
        totp::{parse_totp_uri, TotpToken},
    },
    models::{
        pending_operation::{OpType, PendingOperation},
        totp::{TotpTokenData, TotpTokenList},
        user,
    },
    veilid::pending_ops,
    NETWORK_STATUS, USER,
};

/// TOTP management page.
#[component]
pub fn Totp() -> Element {
    let mut scanned_uri = use_signal(String::new);
    let mut error_message = use_signal(|| None::<String>);
    let mut tokens = use_signal(Vec::new);

    // Load tokens when component mount
    use_resource(move || async move {
        if let Some(user) = USER.read().as_ref() {
            let username = user.username().to_string();

            match TotpTokenList::load(&username).await {
                Ok(mut token_list) => {
                    // Try to sync from DHT
                    if user.keypair.is_some()
                        && !user.dht_key().is_empty()
                        && let Ok(dht_key) = RecordKey::from_str(user.dht_key())
                        && let Some(secret) = user::dht_secret_for_username(&username).await
                        && let Ok(remote_tokens) = TotpTokenList::load_from_dht(dht_key, &secret).await
                    {
                        token_list.merge(&remote_tokens);
                    }

                    let token_data = token_list
                        .tokens
                        .into_iter()
                        .map(|token| {
                            let code = generate_code(&token).unwrap_or_else(|_| "ERROR".to_string());
                            let seconds_remaining = get_seconds_remaining(&token).unwrap_or(30);
                            (token, code, seconds_remaining)
                        });

                    tokens.set(token_data.collect());
                }
                Err(e) => {
                    error_message.set(Some(format!("Failed to load tokens: {e}")));
                }
            }
        }
    });

// Update codes using adaptive timing system
use_future(move || async move {
    let timer = get_timer("totp", std::time::Duration::from_secs(30)).await;
    
    loop {
        if tokens.read().is_empty() {
            drop(tokens.read());
            // Sleep longer when no tokens exist
            timer.sleep_until_needed().await;
            continue;
        }

        let current_tokens = tokens.read().clone();
        let mut updated_tokens = Vec::with_capacity(current_tokens.len());
        let mut needs_update = false;
        let mut min_seconds_remaining = u64::MAX;

        for (token, code, seconds_remaining) in current_tokens {
            let new_seconds_remaining = get_seconds_remaining(&token).unwrap_or(30);
            
            // Track the minimum time until any token expires
            min_seconds_remaining = min_seconds_remaining.min(new_seconds_remaining);

            let new_code = if new_seconds_remaining > seconds_remaining || code == "ERROR" {
                needs_update = true;
                generate_code(&token).unwrap_or_else(|_| "ERROR".to_string())
            } else {
                code
            };

            updated_tokens.push((token, new_code, new_seconds_remaining));
        }

        if needs_update {
            tokens.set(updated_tokens);
        }

        // Register the next update time with the adaptive timer
        if min_seconds_remaining != u64::MAX {
            let next_update = std::time::Instant::now() + std::time::Duration::from_secs(min_seconds_remaining);
            timer.register_event(next_update).await;
        }
        
        timer.sleep_until_needed().await;
    }
});

    let can_scan = qr_scanner::can_scan();

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md",
                h1 { class: "text-xl font-bold text-center mb-6", "Two-Factor Authentication" }

                if let Some(error) = error_message() {
                    div { class: "alert alert-error mb-4",
                        span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                        span { "{error}" }
                    }
                }

                div { class: "card bg-base-100 shadow-md mb-6",
                    div { class: "card-body",
                        h2 { class: "card-title", "Add New TOTP Token" }
                        p { class: "text-sm opacity-70 mb-4",
                            "Scan a QR code from your authenticator app or enter token details manually."
                        }

                        div { class: "join w-full mb-4",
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
                                        spawn(async move {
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
                                spawn(async move {
                                    if let Err(e) = add_token(&uri).await {
                                        error_message.set(Some(e));
                                    } else {
                                        scanned_uri.set(String::new());
                                        error_message.set(Some("Token added successfully!".to_string()));
                                        spawn(async move {
                                            sleep_ms(3000).await;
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
                        h2 { class: "text-lg font-semibold", "Your Tokens" }
                        div { class: "space-y-3",
                            for (token, code, seconds_remaining) in tokens.read().iter() {
                                {
                                    let token = token.clone();
                                    let code = code.clone();
                                    let seconds_remaining = *seconds_remaining;
                                    let issuer = token.issuer.clone();
                                    let account_name = token.account_name.clone();
                                    rsx! {
                                        TokenCard {
                                            token,
                                            code,
                                            seconds_remaining,
                                            on_remove: move |()| {
                                                let issuer = issuer.clone();
                                                let account_name = account_name.clone();
                                                spawn(async move {
                                                    remove_token(&issuer, &account_name).await;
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
    let percentage = seconds_remaining * 100 / u64::from(token.period);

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
                    div { class: "text-2xl font-mono font-bold tracking-wider text-center my-2",
                        "{code}"
                    }

                    div { class: "w-full bg-base-200 rounded-full h-2",
                        div {
                            class: "bg-primary h-2 rounded-full",
                            style: "width: {percentage}%",
                        }
                    }

                    div { class: "text-xs text-center mt-1 opacity-70",
                        "{seconds_remaining}s remaining"
                    }
                }
            }
        }
    }
}

// ── Helper functions ─────────────────────────────────────────────────────

async fn add_token(uri: &str) -> Result<(), String> {
    let parsed = parse_totp_uri(uri).map_err(|e| format!("Invalid TOTP URI: {e}"))?;

    let token = TotpTokenData::new(
        parsed.issuer,
        parsed.account_name,
        parsed.secret,
        parsed.algorithm,
        parsed.digits.try_into().unwrap_or(6),
        parsed.period.try_into().unwrap_or(30),
    )
    .map_err(|e| format!("Failed to create token: {e}"))?;

    let user = USER
        .read()
        .as_ref()
        .ok_or_else(|| "No user logged in".to_string())?
        .clone();

    let username = user.username().to_string();

    let mut token_list = TotpTokenList::load(&username)
        .await
        .map_err(|e| format!("Failed to load tokens: {e}"))?;

    token_list.add_token(token);

    token_list
        .save(&username)
        .await
        .map_err(|e| format!("Failed to save token: {e}"))?;

    queue_or_sync_totp(&username, &token_list).await;

    Ok(())
}

async fn queue_or_sync_totp(username: &str, token_list: &TotpTokenList) {
    let status = NETWORK_STATUS.read();

    if status.is_attached && status.public_internet_ready {
        let user = match USER.read().as_ref() {
            Some(u) => u.clone(),
            None => return,
        };

        if let Some(keypair) = user.keypair.as_ref()
            && !user.dht_key().is_empty()
            && let Ok(dht_key) = RecordKey::from_str(user.dht_key())
            && let Some(secret) = user::dht_secret_for_username(username).await
        {
            if let Err(e) = token_list.sync_to_dht(dht_key, keypair.clone(), &secret).await {
                warn!("Direct TOTP sync failed, enqueueing: {e}");
                enqueue_totp_op(username, token_list).await;
            }
        }
    } else {
        enqueue_totp_op(username, token_list).await;
    }
}

async fn enqueue_totp_op(username: &str, token_list: &TotpTokenList) {
    if let Ok(payload) = reconcile_to_automerge(None, token_list) {
        let op = PendingOperation::new(username, OpType::Totp, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

async fn remove_token(issuer: &str, account_name: &str) {
    let user = match USER.read().as_ref() {
        Some(u) => u.clone(),
        None => return,
    };

    let username = user.username().to_string();

    let Ok(mut token_list) = TotpTokenList::load(&username).await else {
        return;
    };

    if !token_list.remove_token(issuer, account_name) {
        return;
    }

    if token_list.save(&username).await.is_err() {
        return;
    }

    queue_or_sync_totp(&username, &token_list).await;
}

fn generate_code(token: &TotpTokenData) -> anyhow::Result<String> {
    TotpToken {
        issuer: token.issuer.clone(),
        account_name: token.account_name.clone(),
        secret: token.secret.clone(),
        algorithm: token.to_algorithm(),
        digits: token.digits as usize,
        period: token.period.into(),
    }
    .generate_current()
}

fn get_seconds_remaining(token: &TotpTokenData) -> anyhow::Result<u64> {
    TotpToken {
        issuer: token.issuer.clone(),
        account_name: token.account_name.clone(),
        secret: token.secret.clone(),
        algorithm: token.to_algorithm(),
        digits: token.digits as usize,
        period: token.period.into(),
    }
    .seconds_remaining()
}
