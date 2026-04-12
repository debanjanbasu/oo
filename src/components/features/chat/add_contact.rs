//! Contact exchange dialog: share your QR and scan/paste others.

use dioxus::prelude::*;

use crate::{
    USER,
    chat::chat_helpers::{add_contact_from_input, parse_contact_input},
    components::shared::{QrAcquireButtons, QrShareCard},
    helpers::spawn,
    platform::{
        qr::ShareableQrData,
        share_urls::{compact_identity, contact_deep_link, contact_share_url, ShareBundle},
    },
    storage::background_errors::report_nonfatal,
};

/// Dialog for exchanging contacts via QR code or manual entry.
#[component]
pub fn AddContact(on_close: EventHandler<()>) -> Element {
    let mut contact_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<String>);
    let mut qr_error = use_signal(|| None::<String>);

    // Generate shareable QR from current user identity.
    // peek() avoids subscribing inside the ReactiveContext — identity
    // changes don't need to regenerate the QR mid-dialog.
    let share_data = use_resource(move || async move {
        let (dht_key, username) = {
            let guard = USER.peek();
            let user = guard.as_ref()?;
            let dht = user.dht_key_arc();
            let name = user.username().to_owned();
            if dht.is_empty() {
                return None;
            }
            (dht, name)
        };
        let payload = format!("{username}|{dht_key}");
        let deep = contact_deep_link(&username, &dht_key);
        let compact = compact_identity(&username, &dht_key);
        let share_text = ShareBundle {
            title: Some("Add me on oo".to_string()),
            username: Some(username.clone()),
            deep_link: Some(deep),
            ..ShareBundle::default()
        }
        .to_multiline_text();
        let qr_link = contact_share_url(&username, &dht_key);
        match ShareableQrData::generate(&payload, qr_link).await {
            Ok(qr) => {
                qr_error.set(None);
                Some((qr, username, compact, share_text))
            }
            Err(e) => {
                qr_error.set(Some(format!("Failed to generate QR code: {e}")));
                None
            }
        }
    });

    rsx! {
        div { class: "fixed inset-0 flex items-center justify-center z-50 p-4",
            onclick: move |_| on_close.call(()),
            div {
                class: "card bg-base-200 shadow-xl w-full max-w-sm max-h-full",
                onclick: move |ev| ev.stop_propagation(),
                div { class: "card-body overflow-y-auto",
                    div { class: "flex justify-between items-center mb-4",
                        h2 { "Add Contact" }
                        button {
                            class: "btn btn-sm btn-ghost btn-circle",
                            onclick: move |_| on_close.call(()),
                            span { class: "icon-[heroicons--x-mark]" }
                        }
                    }

                    // Share your QR
                    if let Some(err) = qr_error() {
                        div { class: "text-error text-xs text-center mb-2", "{err}" }
                    }
                    if let Some(Some((qr, username, copy_text, share_text))) = share_data.read().clone() {
                        div { class: "mb-6",
                            QrShareCard {
                                title: "Your Contact QR",
                                description: "Share this QR code or link so others can add you as a contact.",
                                webp: qr.webp,
                                link: qr.link,
                                download_filename: "oo-contact.webp",
                                share_message: None,
                                copy_text: Some(copy_text),
                                share_text: Some(share_text),
                                details: rsx! {
                                    p { class: "text-center mt-2", "@{username}" }
                                },
                            }
                        }
                        div { class: "divider", "OR" }
                    }

                    // Scan or enter contact info
                    div {
                        h3 { class: "mb-2", "Add a Contact" }
                        div { class: "join w-full",
                            input {
                                r#type: "text",
                                class: "input input-sm join-item w-full",
                                placeholder: "Username, identity link (oo://contact?…), or shared text",
                                value: contact_input,
                                oninput: move |ev| {
                                    scan_error.set(None);
                                    contact_input.set(ev.value());
                                },
                            }
                            QrAcquireButtons {
                                on_result: move |result: String| {
                                    scan_error.set(None);
                                    contact_input.set(result.clone());
                                    // Auto-submit if the scanned payload is valid
                                    if parse_contact_input(&result).is_ok() {
                                        let input = result;
                                        spawn(async move {
                                            if let Err(e) = add_contact_from_input(&input).await {
                                                report_nonfatal(
                                                    "components.chat.add_contact",
                                                    "Failed to add contact from QR",
                                                    &e,
                                                );
                                                scan_error.set(Some(match e {
                                                    crate::chat::chat_helpers::ChatInputError::ContactExists => {
                                                        "This contact is already in your list.".to_string()
                                                    }
                                                    crate::chat::chat_helpers::ChatInputError::SelfContact => {
                                                        "You cannot add yourself as a contact.".to_string()
                                                    }
                                                    _ => "Failed to add contact. Please try again.".to_string(),
                                                }));
                                            } else {
                                                on_close.call(());
                                            }
                                        });
                                    }
                                },
                                scan_aria_label: "Scan contact QR",
                                upload_aria_label: "Upload contact QR",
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
                            class: "btn btn-sm btn-secondary",
                            disabled: contact_input.read().trim().is_empty(),
                            onclick: move |_| {
                                let input = contact_input.read().trim().to_string();
                                spawn(async move {
                                    if let Err(e) = add_contact_from_input(&input).await {
                                        report_nonfatal(
                                            "components.chat.add_contact",
                                            "Failed to add contact",
                                            &e,
                                        );
                                        scan_error.set(Some(match e {
                                            crate::chat::chat_helpers::ChatInputError::InvalidFormat
                                            | crate::chat::chat_helpers::ChatInputError::InputTooLong
                                            | crate::chat::chat_helpers::ChatInputError::InvalidUsername => {
                                                "Invalid contact format. Use username|dht_key or scan a valid QR code."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::InvalidDhtKey => {
                                                "Invalid contact key format."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::ContactExists => {
                                                "This contact is already in your list."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::SelfContact => {
                                                "You cannot add yourself as a contact."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::NoIdentity => {
                                                "Finish onboarding before adding contacts."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::NotLoggedIn => {
                                                "Sign in again and retry adding the contact."
                                                    .to_string()
                                            }
                                            crate::chat::chat_helpers::ChatInputError::SaveFailed(_) => {
                                                "Unable to save this contact right now. Please try again."
                                                    .to_string()
                                            }
                                        }));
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
