//! TOTP (Time-based One-Time Password) page.

use std::str::FromStr;

use dioxus::prelude::*;
use veilid_core::RecordKey;

use crate::{
    components::shared::CenteredPage,
    helpers::{
        async_utils::sleep_ms,
        automerge::reconcile_to_automerge,
        qr_scanner,
        sync_status::queue_or_sync,
        totp::{parse_totp_uri, TotpToken},
    },
    models::{
        pending_operation::{OpType, PendingOperation},
        totp::{TotpTokenData, TotpTokenList},
        user,
    },
    veilid::{dht_sync, pending_ops},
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

    // Only re-fetch tokens when identity-relevant fields change.
    let totp_identity = use_memo(move || {
        USER.read()
            .as_ref()
            .map(|u| (u.username().to_string(), u.keypair.clone(), u.dht_key().to_string()))
    });

    // Load tokens when component mounts or identity changes.
    use_resource(move || async move {
        let Some((username, keypair, dht_key_str)) = totp_identity() else {
            return;
        };

        match TotpTokenList::load(&username).await {
            Ok(mut token_list) => {
                // Try to sync from DHT via child record
                if let Some(kp) = keypair.as_ref()
                    && !dht_key_str.is_empty()
                    && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
                    && let Some(secret) = user::dht_secret_for_username(&username).await
                    && let Ok(totp_key) = dht_sync::resolve_totp_child_key(dht_key, &secret, kp).await
                    && let Ok(remote_tokens) = TotpTokenList::load_from_dht(totp_key, &secret).await
                {
                    token_list.merge(&remote_tokens);
                }

                let token_data = token_list
                    .tokens
                    .into_iter()
                    .map(|token| {
                        let (code, seconds_remaining) = generate_code_and_remaining(&token);
                        (token, code, seconds_remaining)
                    });

                tokens.set(token_data.collect());
            }
            Err(e) => {
                error_message.set(Some(format!("Failed to load tokens: {e}")));
            }
        }
    });

// Update codes every second to show countdown
use_future(move || async move {
    loop {
        if tokens.read().is_empty() {
            drop(tokens.read());
            sleep_ms(COUNTDOWN_UPDATE_INTERVAL_MS).await;
            continue;
        }

        let mut t = tokens.write();

        for (token, code, seconds_remaining) in t.iter_mut() {
            let new_seconds_remaining = get_seconds_remaining(token);

            // Regenerate code when timer hits 0 or on first render
            if new_seconds_remaining == 0 || *seconds_remaining == u64::MAX || code == "ERROR" {
                *code = generate_code(token).unwrap_or_else(|_| "ERROR".to_string());
            }
            *seconds_remaining = new_seconds_remaining;
        }
        drop(t);

        // Sleep for countdown update interval using system timers
        sleep_ms(COUNTDOWN_UPDATE_INTERVAL_MS).await;
    }
});

    let can_scan = qr_scanner::can_scan();

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md text-xs",
                h1 { class: "text-base font-bold text-center mb-6", "Two-Factor Authentication" }

                if let Some(error) = error_message() {
                    div { class: "alert alert-error mb-4",
                        span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                        span { "{error}" }
                    }
                }

                div { class: "card bg-base-100 shadow-md mb-6",
                    div { class: "card-body",
                        h2 { class: "text-sm font-semibold", "Add New TOTP Token" }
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

                    div { class: "text-xs text-center mt-1 opacity-70",
                        "{display_remaining}s remaining"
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
    );

    let username = USER
        .read()
        .as_ref()
        .ok_or_else(|| "No user logged in".to_string())?
        .username()
        .to_string();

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
    let username = username.to_string();
    let token_list = token_list.clone();
    queue_or_sync(
        || do_sync_totp(&username, &token_list),
        || enqueue_totp_op(&username, &token_list),
    )
    .await;
}

async fn do_sync_totp(username: &str, token_list: &TotpTokenList) -> anyhow::Result<()> {
    let (keypair, dht_key_str) = {
        let guard = USER.read();
        let Some(u) = guard.as_ref() else {
            return Ok(());
        };
        (u.keypair.clone(), u.dht_key().to_string())
    };
    if let Some(keypair) = keypair.as_ref()
        && !dht_key_str.is_empty()
        && let Ok(dht_key) = RecordKey::from_str(&dht_key_str)
        && let Some(secret) = user::dht_secret_for_username(username).await
    {
        let totp_key = dht_sync::resolve_totp_child_key(dht_key, &secret, keypair).await?;
        token_list
            .sync_to_dht(totp_key, keypair.clone(), &secret)
            .await?;
    }
    Ok(())
}

async fn enqueue_totp_op(username: &str, token_list: &TotpTokenList) {
    if let Ok(payload) = reconcile_to_automerge(None, token_list) {
        let op = PendingOperation::new(username, OpType::Totp, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

async fn remove_token(issuer: &str, account_name: &str) {
    let Some(username) = USER.read().as_ref().map(|u| u.username().to_string()) else {
        return;
    };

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

fn to_totp_token(token: &TotpTokenData) -> TotpToken {
    TotpToken {
        issuer: token.issuer.clone(),
        account_name: token.account_name.clone(),
        secret: token.secret.clone(),
        algorithm: token.to_algorithm(),
        digits: token.digits as usize,
        period: token.period.into(),
    }
}

fn generate_code_and_remaining(token: &TotpTokenData) -> (String, u64) {
    to_totp_token(token)
        .generate_code_and_remaining()
        .unwrap_or_else(|_| ("ERROR".to_string(), 30))
}

fn generate_code(token: &TotpTokenData) -> anyhow::Result<String> {
    to_totp_token(token).generate_current()
}

fn get_seconds_remaining(token: &TotpTokenData) -> u64 {
    to_totp_token(token).seconds_remaining()
}
