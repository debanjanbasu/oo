//! Contact exchange dialog: share your QR and scan/paste others.

use dioxus::prelude::*;

use crate::{
    USER,
    chat::chat_helpers::{ChatInputError, add_contact_from_input, parse_contact_input},
    components::shared::{
        ModalDialog, QrAcquireButtons, QrShareCard, close_modal_dialog, use_modal_dialog_id,
    },
    helpers::spawn,
    platform::{
        qr::ShareableQrData,
        share_urls::{ShareBundle, compact_identity, contact_deep_link, contact_share_url},
    },
    storage::background_errors::report_nonfatal,
};

/// C-S1: maps a `ChatInputError` to a user-facing `&'static str` message.
const fn contact_input_error_message(err: &ChatInputError) -> &'static str {
    match err {
        ChatInputError::InvalidFormat
        | ChatInputError::InputTooLong
        | ChatInputError::InvalidUsername => {
            "Invalid contact format. Use username|dht_key or scan a valid QR code."
        }
        ChatInputError::InvalidDhtKey => "Invalid contact key format.",
        ChatInputError::ContactExists => "This contact is already in your list.",
        ChatInputError::SelfContact => "You cannot add yourself as a contact.",
        ChatInputError::NoIdentity => "Finish onboarding before adding contacts.",
        ChatInputError::NotLoggedIn => "Sign in again and retry adding the contact.",
        ChatInputError::SaveFailed(_) => "Unable to save this contact right now. Please try again.",
    }
}

fn dismiss_add_contact(dialog_id: &str, on_close: &EventHandler<()>) {
    close_modal_dialog(dialog_id);
    on_close.call(());
}

/// Dialog for exchanging contacts via QR code or manual entry.
#[component]
pub fn AddContact(on_close: EventHandler<()>) -> Element {
    let dialog_id = use_modal_dialog_id("add-contact-dialog");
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
        let share_text = format!(
            "{}\n\n{}",
            ShareBundle {
                title: Some("Add me on oo".to_string()),
                username: Some(username.clone()),
                deep_link: Some(deep),
                ..ShareBundle::default()
            }
            .to_multiline_text(),
            compact,
        );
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

    let dialog_id_for_shell = dialog_id.clone();

    rsx! {
        ModalDialog {
            dialog_id,
            title: "Add Contact",
            panel_class: "w-full max-w-sm max-h-[calc(100dvh-2rem)] overflow-y-auto",
            show_close_button: true,
            close_button_label: "Close add contact dialog",
            on_close: move |()| on_close.call(()),

            div { class: "space-y-4",
                if let Some(err) = qr_error() {
                    div { class: "text-error text-center", "{err}" }
                }
                if let Some(Some((qr, username, copy_text, share_text))) = share_data.read().clone() {
                    div { class: "space-y-4",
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
                        div { class: "divider", "OR" }
                    }
                }

                div { class: "space-y-2",
                    h3 { "Add a Contact" }
                    div { class: "join w-full",
                        input {
                            r#type: "text",
                            class: "input input-sm join-item w-full",
                            placeholder: "Username, identity link (oo://contact?…), or shared text",
                            value: contact_input,
                            autofocus: true,
                            oninput: move |ev| {
                                scan_error.set(None);
                                contact_input.set(ev.value());
                            },
                        }
                        QrAcquireButtons {
                            on_result: {
                                let dialog_id_for_submit = dialog_id_for_shell.clone();
                                let on_close = on_close;
                                move |result: String| {
                                    scan_error.set(None);
                                    contact_input.set(result.clone());
                                    if parse_contact_input(&result).is_ok() {
                                        let input = result;
                                        let dialog_id = dialog_id_for_submit.clone();
                                        let on_close = on_close;
                                        spawn(async move {
                                            if let Err(e) = add_contact_from_input(&input).await {
                                                report_nonfatal(
                                                    "components.chat.add_contact",
                                                    "Failed to add contact from QR",
                                                    &e,
                                                );
                                                scan_error.set(Some(
                                                    contact_input_error_message(&e).to_string(),
                                                ));
                                            } else {
                                                dismiss_add_contact(&dialog_id, &on_close);
                                            }
                                        });
                                    }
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

                div { class: "card-actions justify-end",
                    button {
                        class: "btn btn-sm btn-ghost",
                        onclick: {
                            let dialog_id = dialog_id_for_shell.clone();
                            let on_close = on_close;
                            move |_| dismiss_add_contact(&dialog_id, &on_close)
                        },
                        "Cancel"
                    }
                    button {
                        class: "btn btn-sm btn-secondary",
                        disabled: contact_input.read().trim().is_empty(),
                        onclick: {
                            let on_close = on_close;
                            move |_| {
                                let guard = contact_input.read();
                                let trimmed = guard.trim();
                                if trimmed.is_empty() {
                                    return;
                                }
                                if let Err(e) = parse_contact_input(trimmed) {
                                    scan_error.set(Some(
                                        contact_input_error_message(&e).to_string(),
                                    ));
                                    return;
                                }
                                let input = trimmed.to_string();
                                drop(guard);
                                let dialog_id = dialog_id_for_shell.clone();
                                let on_close = on_close;
                                spawn(async move {
                                    if let Err(e) = add_contact_from_input(&input).await {
                                        report_nonfatal(
                                            "components.chat.add_contact",
                                            "Failed to add contact",
                                            &e,
                                        );
                                        scan_error.set(Some(
                                            contact_input_error_message(&e).to_string(),
                                        ));
                                    } else {
                                        dismiss_add_contact(&dialog_id, &on_close);
                                    }
                                });
                            }
                        },
                        "Add Contact"
                    }
                }
            }
        }
    }
}
