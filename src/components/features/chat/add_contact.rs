//! Contact exchange dialog: share your QR and scan/paste others.

use dioxus::prelude::*;

use crate::{
    USER,
    chat::chat_helpers::add_contact_from_input,
    components::shared::{QrAcquireButtons, QrShareCard},
    helpers::{
        qr::ShareableQrData,
        share::{self, compact_identity, contact_share_url},
        spawn,
        sync::background_errors::report_nonfatal,
    },
};

/// Dialog for exchanging contacts via QR code or manual entry.
#[component]
pub fn AddContact(on_close: EventHandler<()>) -> Element {
    let mut contact_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<String>);

    // Generate shareable QR from current user identity
    let share_data = use_resource(move || async move {
        let (dht_key, username) = {
            let guard = USER.read();
            let user = guard.as_ref()?;
            let dht = user.dht_key_arc();
            let name = user.username().to_owned();
            if dht.is_empty() {
                return None;
            }
            (dht, name)
        };
        let payload = format!("{username}|{dht_key}");
        let link = contact_share_url(&username, &dht_key);
        let compact = compact_identity(&username, &dht_key);
        let share_text = share::ShareBundle {
            title: Some("Add me on oo".to_string()),
            username: Some(username.clone()),
            compact_identity: Some(compact.clone()),
            landing_url: Some(link.clone()),
            raw_payload: Some(payload.clone()),
            ..share::ShareBundle::default()
        }
        .to_multiline_text();
        let qr = ShareableQrData::generate(&payload, link).await.ok()?;
        Some((qr, username, compact, share_text))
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
                    if let Some(Some((qr, username, copy_text, share_text))) = share_data.read().clone() {
                        div { class: "mb-6",
                            QrShareCard {
                                title: "Your Contact QR",
                                description: "Share this QR code or link so others can add you as a contact.",
                                svg: qr.svg,
                                png: qr.png,
                                link: qr.link,
                                image_filename: "oo-contact.svg",
                                download_filename: "oo-contact.png",
                                share_message: None,
                                copy_text: Some(copy_text),
                                share_text: Some(share_text),
                                share_title: Some("Your Contact QR".to_string()),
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
                                placeholder: "username|dht_key or scan QR",
                                value: contact_input,
                                oninput: move |ev| {
                                    scan_error.set(None);
                                    contact_input.set(ev.value());
                                },
                            }
                            QrAcquireButtons {
                                on_result: move |result: String| {
                                    scan_error.set(None);
                                    contact_input.set(result);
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
                                            crate::chat::chat_helpers::ChatInputError::InvalidFormat => {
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
