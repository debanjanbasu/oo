//! Contact exchange dialog: share your QR and scan/paste others.

use dioxus::prelude::*;

use crate::{
    chat::chat_helpers::add_contact_from_input,
    components::shared::{QrAcquireButtons, QrShareCard},
    helpers::{
        qr::ShareableQrData,
        share::{self, compact_identity, contact_share_url},
        spawn,
    },
    USER,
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
            if dht.is_empty() { return None; }
            (dht, name)
        };
        let payload = format!("{username}|{dht_key}");
        let link = contact_share_url(&username, &dht_key);
        let msg = compact_identity(&username, &dht_key);
        let qr = ShareableQrData::generate(&payload, link).await.ok()?;
        Some((qr, username, msg, payload))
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
                            span { class: "icon-[heroicons--x-mark]" }
                        }
                    }

                    // Share your QR
                    if let Some(Some((qr, username, msg, payload))) = share_data.read().clone() {
                        div { class: "mb-6",
                            QrShareCard {
                                title: "Your Contact QR",
                                description: "Share this QR code or link so others can add you as a contact.",
                                svg: qr.svg,
                                png: qr.png,
                                link: qr.link.clone(),
                                image_filename: "oo-contact.svg",
                                download_filename: "oo-contact.png",
                                share_message: None,
                                copy_text: Some(msg.clone()),
                                share_text: Some({
                                    let share_bundle = share::ShareBundle {
                                        title: Some("Add me on oo".to_string()),
                                        username: Some(username.clone()),
                                        compact_identity: Some(msg.clone()),
                                        landing_url: Some(qr.link.clone()),
                                        raw_payload: Some(payload.clone()),
                                        ..share::ShareBundle::default()
                                    };
                                    share_bundle.to_multiline_text()
                                }),
                                share_title: Some("Your Contact QR".to_string()),
                                details: rsx! {
                                    p { class: "text-center font-bold mt-2", "@{username}" }
                                },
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
                            class: "btn btn-secondary btn-sm",
                            disabled: contact_input.read().trim().is_empty(),
                            onclick: move |_| {
                                let input = contact_input.read().trim().to_string();
                                spawn(async move {
                                    if let Err(e) = add_contact_from_input(&input).await {
                                        scan_error.set(Some(e.to_string()));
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
