//! Chat contacts list with add contact flow.

use dioxus::prelude::*;

use crate::{
components::{
features::chat::add_contact::AddContact,
shared::CenteredPage,
},
models::chat::contact::{ChatContact, ContactList},
USER,
};

/// Main chat page showing contacts list.
#[component]
pub fn ChatList() -> Element {
    let mut contacts = use_signal(Vec::<ChatContact>::new);
    let mut show_add = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);

    let username_memo = use_memo(move || {
        USER.read().as_ref().map(|u| u.username().to_string())
    });

    // Load contacts when identity changes
    use_resource(move || async move {
        let Some(username) = username_memo() else {
            return;
        };
        match ContactList::load(&username).await {
            Ok(list) => contacts.set(list.contacts),
            Err(e) => error.set(Some(format!("Failed to load contacts: {e}"))),
        }
    });

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md text-xs",
                div { class: "flex items-center justify-between mb-4",
                    h1 { class: "text-base font-bold", "Chat" }
                    button {
                        class: "btn btn-primary btn-sm",
                        onclick: move |_| show_add.set(true),
                        span { class: "icon-[heroicons--plus] size-4" }
                        "Add Contact"
                    }
                }

                if let Some(err) = error() {
                    div { class: "alert alert-error mb-4",
                        span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                        span { "{err}" }
                    }
                }

                if *show_add.read() {
                    AddContact {
                        on_close: move |()| show_add.set(false),
                    }
                }

                if contacts.read().is_empty() {
                    div { class: "text-center py-8 text-base-content/50",
                        p { "No contacts yet." }
                        p { class: "text-sm mt-2", "Share your QR code to connect with someone." }
                    }
                } else {
                    div { class: "space-y-1",
                        for contact in contacts.read().iter() {
                            {
                                let key = contact.id.clone();
                                let name = contact.display_name.clone();
                                let username = contact.username.clone();
                                let conv_key = contact.conversation_record_key.clone();
                                rsx! {
                                    a {
                                        key: "{key}",
                                        class: "flex items-center gap-3 p-3 rounded-btn hover:bg-base-200 transition-colors cursor-pointer",
                                        href: if conv_key.is_empty() { "#" } else { "/chat/{conv_key}" },
                                        div { class: "avatar placeholder",
                                            div { class: "bg-primary text-primary-content rounded-full w-10",
                                                span { class: "text-sm font-bold",
                                                    "{name.chars().next().unwrap_or('?')}"
                                                }
                                            }
                                        }
                                        div { class: "flex-1 min-w-0",
                                            p { class: "font-semibold truncate", "{name}" }
                                            p { class: "text-base-content/50 truncate text-sm",
                                                "@{username}"
                                            }
                                        }
                                        if conv_key.is_empty() {
                                            span { class: "badge badge-warning badge-sm", "Pending" }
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
