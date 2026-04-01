//! Add contact dialog with QR code share and scan.

use dioxus::prelude::*;

use veilid_core::bytes::Bytes;

use crate::{
    components::shared::{QrAcquireButtons, QrShareCard},
    helpers::{
        chat::add_contact_from_input,
        qr::{render_png, render_svg},
        spawn, spawn_blocking,
    },
    USER,
};

/// Dialog for adding a new contact via QR code or manual entry.
#[component]
pub fn AddContact(on_close: EventHandler<()>) -> Element {
    let mut contact_input = use_signal(String::new);
    let mut scan_error = use_signal(|| None::<String>);

    // Generate shareable QR from current user identity
    let share_data = use_resource(move || async move {
        let user_guard = USER.read();
        let user = user_guard.as_ref()?;
        let dht_key = user.dht_key_arc();
        let username = user.username().to_owned();
        drop(user_guard);
        if dht_key.is_empty() {
            return None;
        }
        let payload = format!("{username}|{dht_key}");
        let link = format!("oo://chat?dht={dht_key}&user={username}");
        let (svg, png) = spawn_blocking(move || {
            let svg = render_svg(&payload).ok()?;
            let png = Bytes::from(render_png(&payload, 8).ok()?);
            Some((svg, png))
        })
        .await
        .ok()??;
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
                            span { class: "icon-[heroicons--x-mark]" }
                        }
                    }

                    // Share your QR
                    if let Some(Some((svg, png, link, username))) = share_data.read().clone() {
                        div { class: "mb-6",
                            QrShareCard {
                                title: "Your Contact QR",
                                description: "Share this QR code or link so others can add you as a contact.",
                                svg,
                                png,
                                link,
                                image_filename: "oo-contact.svg",
                                download_filename: "oo-contact.png",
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
