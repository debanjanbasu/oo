//! TOTP (Time-based One-Time Password) page.

use dioxus::prelude::*;

use crate::{
    components::shared::{CenteredPage, QrAcquireButtons},
    helpers::{
        async_utils::{now_epoch_millis, now_epoch_secs, sleep_ms},
        spawn,
        validation::totp::validate_totp_uri_full,
    },
    models::totp::{TotpTokenData, TotpTokenList},
    platform::share,
    storage::{
        background_errors::report_nonfatal,
        store_trait::{CrdtModel, load_local},
    },
    user::ctx::UserCtx,
};

/// Countdown updates every second for smooth UI display.
const COUNTDOWN_UPDATE_INTERVAL_MS: u64 = 1000;

/// Auto-dismiss success toast after this many milliseconds.
const TOAST_AUTO_DISMISS_MS: u64 = 3000;

#[allow(clippy::future_not_send)]
fn use_totp_second_tick(enabled: Memo<bool>) -> Signal<u64> {
    let mut tick = use_signal(now_epoch_secs);

    // `use_resource` tracks the memo reactively, cancelling the prior loop when
    // tokens disappear and starting a fresh mounted-scoped loop when they
    // arrive later.
    use_resource(move || {
        let enabled = enabled();
        async move {
            tick.set(now_epoch_secs());
            if !enabled {
                return;
            }
            loop {
                let wait_ms = COUNTDOWN_UPDATE_INTERVAL_MS
                    .saturating_sub(now_epoch_millis() % COUNTDOWN_UPDATE_INTERVAL_MS)
                    .max(1);
                sleep_ms(wait_ms).await;
                tick.set(now_epoch_secs());
            }
        }
    });

    tick
}

fn shared_period(tokens: &[TotpTokenData]) -> Option<u32> {
    let period = tokens.first()?.period;
    (period > 0 && tokens.iter().all(|token| token.period == period)).then_some(period)
}

/// TOTP management page.
#[component]
pub fn Totp() -> Element {
    let mut scanned_uri = use_signal(String::new);
    let mut success_message = use_signal(|| None::<String>);
    let mut action_error = use_signal(|| None::<String>);
    let mut token_data: Signal<Vec<TotpTokenData>> = use_signal(Vec::new);
    let countdown_enabled = use_memo(move || !token_data.read().is_empty());
    let tick = use_totp_second_tick(countdown_enabled);
    let user_ctx = use_memo(UserCtx::try_current);

    // Load tokens initially (DHT sync handled by watcher/drain loop)
    use_resource(move || {
        let ctx = user_ctx();
        async move {
            let Some(ctx) = ctx else { return Ok(()) };
            let list = load_local::<TotpTokenList>(ctx.storage_key()).await?;
            token_data.set(list.tokens.into_values().collect());
            Ok::<(), anyhow::Error>(())
        }
    });

    let add_token = move |uri: String| {
        let ctx = user_ctx();
        async move {
            let Some(ctx) = ctx else {
                return Err("Not logged in".to_string());
            };
            let mut list = load_local::<TotpTokenList>(ctx.storage_key())
                .await
                .unwrap_or_default();
            let data = list.add_from_uri(&uri).map_err(|e| e.to_string())?;
            list.persist_and_sync(&ctx)
                .await
                .map_err(|e| e.to_string())?;

            token_data.write().push(data);
            Ok::<(), String>(())
        }
    };

    let remove_token = move |idx: usize| {
        let ctx = user_ctx();
        async move {
            let ctx = ctx.ok_or_else(|| anyhow::anyhow!("Not logged in"))?;
            let mut list = load_local::<TotpTokenList>(ctx.storage_key()).await?;
            let Some((issuer, account_name)) = token_data
                .read()
                .get(idx)
                .map(|token| (token.issuer.clone(), token.account_name.clone()))
            else {
                return Ok(());
            };
            if list.remove_token(&issuer, &account_name) {
                list.persist_and_sync(&ctx).await?;
                token_data.write().retain(|token| {
                    !(token.issuer == issuer && token.account_name == account_name)
                });
            }
            Ok::<(), anyhow::Error>(())
        }
    };

    // Real-time full validation — parse, decode secret, generate code
    let validation_error = use_memo(move || {
        let uri = scanned_uri.read();
        if uri.is_empty() {
            return None;
        }
        validate_totp_uri_full(&uri)
            .err()
            .map(|err| err.to_string())
    });
    let uri_is_valid =
        use_memo(move || !scanned_uri.read().is_empty() && validation_error.read().is_none());

    rsx! {
      CenteredPage {
        div { class: "w-full max-w-sm",
          h1 { class: "text-center mb-6", "Authenticator" }

          // Add token form
          div { class: "card bg-base-200 mb-6 shadow-sm",
            div { class: "card-body p-4 gap-4",
              if let Some(ref msg) = *success_message.read() {
                div { class: "alert alert-success p-2", "{msg.to_string()}" }
              }

              div {
                class: if scanned_uri.read().is_empty() || uri_is_valid() { "join w-full" } else { "join w-full validator-error" },
                input {
                  r#type: "text",
                  class: "input input-sm validator join-item w-full",
                  placeholder: "otpauth://totp/… (HOTP not supported)",
                  value: scanned_uri,
                  oninput: move |ev| {
                      action_error.set(None);
                      scanned_uri.set(ev.value());
                  },
                }
                QrAcquireButtons {
                  on_result: move |uri: String| {
                      action_error.set(None);
                      scanned_uri.set(uri);
                  },
                  scan_aria_label: "Scan TOTP QR code",
                  upload_aria_label: "Upload TOTP QR image",
                }
              }
              if let Some(ref err) = *validation_error.read() {
                p { class: "validator-hint text-error", "{err.to_string()}" }
              } else if let Some(ref err) = *action_error.read() {
                p { class: "validator-hint text-error", "{err.to_string()}" }
              } else {
                p { class: "validator-hint",
                  "Paste a URI, scan a QR code, or upload a QR image"
                }
              }

              button {
                class: "btn btn-sm btn-secondary w-full",
                disabled: !uri_is_valid(),
                onclick: move |_| {
                  let uri = scanned_uri();
                  spawn(async move {
                    if let Err(e) = add_token(uri).await {
                      report_nonfatal("components.totp", "Failed to add token", &e);
                      action_error.set(Some(
                          "Unable to add token right now. Please check the URI and try again."
                              .to_string(),
                      ));
                    } else {
                      action_error.set(None);
                      scanned_uri.set(String::new());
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
                p { class: "mt-2", "Scan a QR code to get started." }
            }
        } else {
            {
                let _current_second = tick();
                let tokens = token_data.read();
                let shared_period = shared_period(tokens.as_slice());
                let shared_remaining =
                    shared_period.map(|_| tokens.first().map_or(0, TotpTokenData::seconds_remaining));
                rsx! {
                    div { class: "space-y-4",
                        div { class: "flex items-center gap-3",
                            h2 { "Your Tokens" }
                            div { class: "flex-1" }
                            if let Some(remaining) = shared_remaining {
                                div { class: "flex items-center gap-2 opacity-60",
                                    div { class: "countdown",
                                        span { style: "--value:{remaining};" }
                                    }
                                    span { "s" }
                                }
                            }
                        }
                        if let Some(period) = shared_period {
                            progress {
                                class: "progress progress-secondary w-full",
                                value: "{shared_remaining.unwrap_or(0)}",
                                max: "{period}",
                            }
                        }
                        div { class: "space-y-3",
                            {tokens.iter().enumerate().map(|(idx, token)| {
                                rsx! {
                                    TokenCard {
                                        token: token.clone(),
                                        show_timing: shared_period.is_none(),
                                        on_remove: move |()| {
                                            spawn(async move {
                                                if let Err(e) = remove_token(idx).await {
                                                    report_nonfatal(
                                                        "components.totp",
                                                        "Failed to remove token",
                                                        &e,
                                                    );
                                                    action_error.set(Some(
                                                        "Unable to remove token right now. Please try again."
                                                            .to_string(),
                                                    ));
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
fn TokenCard(token: TotpTokenData, show_timing: bool, on_remove: EventHandler<()>) -> Element {
    let code = token.calculate_token().ok();
    let show_timing = show_timing && code.is_some() && token.period > 0;
    let remaining = token.seconds_remaining();

    rsx! {
        div { class: "card bg-base-200 shadow",
            div { class: "card-body p-3",
                div { class: "flex items-center gap-3",
                    div { class: "flex-1 min-w-0",
                        h3 { class: "truncate", "{token.issuer}" }
                        p { class: "opacity-60 truncate", "{token.account_name}" }
                    }
                    if let Some(code) = code.clone() {
                        button {
                            class: "btn btn-sm btn-ghost gap-1 font-mono",
                            "aria-label": "Copy code",
                            onclick: move |_| {
                                let code = code.clone();
                                spawn(async move {
                                    share::copy_to_clipboard(&code).await;
                                });
                            },
                            "{code.to_string()}"
                            span { class: "icon-[heroicons--clipboard-document] opacity-50" }
                        }
                    } else {
                        span { class: "badge badge-error badge-outline", "Unavailable" }
                    }
                    button {
                        class: "btn btn-sm btn-ghost btn-circle opacity-40 hover:opacity-100",
                        "aria-label": "Remove token",
                        onclick: move |_| on_remove.call(()),
                        span { class: "icon-[heroicons--trash]" }
                    }
                }
                if code.is_none() {
                    p { class: "mt-3 text-sm text-error",
                        "Unable to generate a code for this token right now. Remove it and add it again."
                    }
                }
                if show_timing {
                    div { class: "mt-3 space-y-1",
                        div { class: "flex items-center gap-2 text-xs text-base-content/60",
                            div { class: "countdown",
                                span { style: "--value:{remaining};" }
                            }
                            span { "s remaining" }
                        }
                        progress {
                            class: "progress progress-secondary w-full h-1.5",
                            value: "{remaining}",
                            max: "{token.period}",
                        }
                    }
                }
            }
        }
    }
}
