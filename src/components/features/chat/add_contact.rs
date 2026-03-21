//! Add contact dialog with QR code share and scan.

use dioxus::prelude::*;

use crate::{
helpers::{
automerge::reconcile_to_automerge,
qr::{render_png, render_svg},
qr_scanner,
share,
sync_status::queue_or_sync,
},
models::{
chat::contact::{ChatContact, ContactList},
chat::conversation::{ConversationEntry, ConversationIndex},
pending_operation::{OpType, PendingOperation},
user,
},
veilid::{dht_sync, pending_ops},
USER,
};

/// Dialog for adding a new contact via QR code or manual entry.
#[component]
pub fn AddContact(on_close: EventHandler<()>) -> Element {
    let mut contact_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<String>);
    let can_scan = qr_scanner::can_scan();

    // Generate shareable QR from current user identity
    let share_data = use_memo(move || {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return None;
        };
        let dht_key = user.dht_key().to_string();
        let username = user.username().to_string();
        if dht_key.is_empty() {
            return None;
        }
        let payload = format!("{username}|{dht_key}");
        let svg = render_svg(&payload).ok()?;
        let png = render_png(&payload, 8).ok()?;
        let link = format!("oo://chat?dht={dht_key}&user={username}");
        Some((svg, png, link, username))
    });

    rsx! {
        div { class: "fixed inset-0 bg-black/50 flex items-center justify-center z-50 p-4",
            onclick: move |_| on_close.call(()),
            div {
                class: "card bg-base-100 shadow-xl w-full max-w-sm text-xs",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "card-body",
                    div { class: "flex justify-between items-center mb-4",
                        h2 { class: "text-sm font-semibold", "Add Contact" }
                        button {
                            class: "btn btn-ghost btn-sm btn-circle",
                            onclick: move |_| on_close.call(()),
                            span { class: "icon-[heroicons--x-mark] size-4" }
                        }
                    }

                    // Share your QR
                    if let Some((ref svg, ref png, ref link, ref username)) = *share_data.read() {
                        div { class: "mb-6",
                            h3 { class: "text-sm font-semibold mb-2", "Your Contact QR" }
                            p { class: "text-base-content/50 mb-3",
                                "Share this QR code or link so others can add you as a contact."
                            }
                            div {
                                class: "w-32 mx-auto cursor-pointer",
                                "aria-label": "Download QR image",
                                onclick: {
                                    let png = png.clone();
                                    move |_| share::download_bytes(&png, "oo-contact.png", "image/png")
                                },
                                div {
                                    class: "[&>svg]:w-full [&>svg]:h-auto",
                                    dangerous_inner_html: "{svg}",
                                }
                            }
                            p { class: "text-center font-bold mt-2", "@{username}" }
                            div { class: "flex justify-center gap-2 mt-2",
                                button {
                                    class: "btn btn-ghost btn-sm",
                                    onclick: {
                                        let svg = svg.clone();
                                        move |_| {
                                            let svg = svg.clone();
                                            async move { share::share_image_svg(&svg, "oo-contact.svg").await; }
                                        }
                                    },
                                    span { class: "icon-[heroicons--photo] size-4" }
                                    "Image"
                                }
                                button {
                                    class: "btn btn-ghost btn-sm",
                                    onclick: {
                                        let link = link.clone();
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
                        div { class: "divider text-sm", "OR" }
                    }

                    // Scan or enter contact info
                    div {
                        h3 { class: "text-sm font-semibold mb-2", "Add a Contact" }
                        div { class: "join w-full",
                            input {
                                r#type: "text",
                                class: "input input-sm join-item w-full",
                                placeholder: "username|dht_key or scan QR",
                                value: contact_input,
                                oninput: move |ev| {
                                    scan_error.set(None);
                                    contact_input.set(ev.value());
                                },
                            }
                            if can_scan {
                                button {
                                    class: "btn btn-secondary btn-sm join-item",
                                    onclick: move |_| {
                                        spawn(async move {
                                            let result = qr_scanner::scan_async().await;
                                            if result.is_empty() {
                                                scan_error.set(Some("No QR code detected".to_string()));
                                                return;
                                            }
                                            contact_input.set(result);
                                        });
                                    },
                                    span { class: "icon-[heroicons--qr-code] size-4" }
                                }
                            }
                        }
                        if let Some(err) = scan_error() {
                            div { class: "text-error mt-1", "{err}" }
                        }
                        p { class: "text-base-content/50 mt-1",
                            "Scan a contact's QR code or paste their username|dht_key"
                        }
                    }

                    div { class: "card-actions justify-end mt-4",
                        button {
                            class: "btn btn-sm btn-ghost",
                            onclick: move |_| on_close.call(()),
                            "Cancel"
                        }
                        button {
                            class: "btn btn-sm btn-primary",
                            disabled: contact_input.read().is_empty(),
                            onclick: move |_| {
                                let input = contact_input();
                                spawn(async move {
                                    if let Err(e) = add_contact_from_input(&input).await {
                                        scan_error.set(Some(e));
                                    } else {
                                        on_close.call(());
                                    }
                                });
                            },
                            "Add Contact"
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn add_contact_from_input(input: &str) -> Result<(), String> {
    use std::str::FromStr;

    let parts: Vec<&str> = input.splitn(2, '|').collect();
    if parts.len() != 2 {
        return Err("Invalid format. Expected: username|dht_key".to_string());
    }
    let username = parts[0].trim();
    let dht_key_str = parts[1].trim();

    if username.is_empty() || dht_key_str.is_empty() {
        return Err("Username and DHT key are required".to_string());
    }

    // Get current user context
    let (current_username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let user = guard.as_ref().ok_or_else(|| "Not logged in".to_string())?;
        (
            user.username().to_string(),
            user.keypair.clone(),
            user.dht_key().to_string(),
        )
    };

let mut contact_list = ContactList::load(&current_username)
.await
.map_err(|e| format!("Failed to load contacts: {e}"))?;

    // Check if contact already exists
    if contact_list.find_by_username(username).is_some() {
        return Err("Contact already exists".to_string());
    }

    // Create conversation record on DHT if we have a keypair
    let mut conversation_key = String::new();
    if let Some(ref kp) = keypair
        && !my_dht_key_str.is_empty()
        && let Ok(my_dht_key) = veilid_core::RecordKey::from_str(&my_dht_key_str)
        && let Some(secret) = user::dht_secret_for_username(&current_username).await
    {
        // Create the conversation DFLT(4) record
        match dht_sync::create_conversation_record(
            username,
            &current_username,
            &secret,
        )
        .await
        {
            Ok((conv_key, _owner)) => {
                conversation_key = conv_key.to_string();

                // Close the record (it will be opened with our keypair when writing)
                let _ = dht_sync::write_remote_pointer(
                    conv_key.clone(),
                    dht_key_str,
                    &secret,
                )
                .await;

                // Add conversation to our conversations child record
                if let Ok(conv_child_key) = dht_sync::resolve_conversations_child_key(
                    my_dht_key,
                    &secret,
                    kp,
                )
                .await
                {
// Load existing conversation index
let mut conv_index = ConversationIndex::load(&current_username)
.await
.unwrap_or_default();

                    // Add new conversation entry
                    let entry = ConversationEntry::new(
                        &conversation_key,
                        username,
                        username,
                        "direct",
                    );
                    conv_index.add_entry(entry);

                    // Save locally
                    let _ = conv_index.save(&current_username).await;

                    // Sync to DHT
                    let _ = conv_index
                        .sync_to_dht(conv_child_key, kp.clone(), &secret)
                        .await;
                }
            }
            Err(e) => {
                #[cfg(debug_assertions)]
                dioxus::logger::tracing::warn!("Failed to create conversation record: {e}");
            }
        }
    }

// Create contact with conversation key
let mut contact = ChatContact::new(username, dht_key_str, username);
    if !conversation_key.is_empty() {
        contact.conversation_record_key = conversation_key;
        contact.status = "active".to_string();
    }
    contact_list.add_contact(contact);

    contact_list
        .save(&current_username)
        .await
        .map_err(|e| format!("Failed to save contact: {e}"))?;

    // Queue chat sync
    queue_or_sync(
        || async {
            if let Some(ref kp) = keypair
                && !my_dht_key_str.is_empty()
                && let Ok(my_dht_key) = veilid_core::RecordKey::from_str(&my_dht_key_str)
                && let Some(secret) =
                    user::dht_secret_for_username(&current_username).await
            {
                if let Ok(contacts_key) =
                    dht_sync::resolve_contacts_child_key(my_dht_key, &secret, kp)
                        .await
                {
                    let _ = contact_list
                        .sync_to_dht(contacts_key, kp.clone(), &secret)
                        .await;
                }
            }
            Ok(())
        },
|| async {
if let Ok(payload) = reconcile_to_automerge(None, &contact_list) {
                let op = PendingOperation::new(&current_username, OpType::Chat, payload);
                let _ = pending_ops::enqueue(op).await;
            }
        },
    )
    .await;

    Ok(())
}
