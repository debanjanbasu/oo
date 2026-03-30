//! Chat contacts list with add contact flow.

use dioxus::prelude::*;

use crate::{
components::{
features::chat::add_contact::AddContact,
shared::CenteredPage,
},
helpers::sync::store_trait::DhtSyncable,
models::chat::contact::{ChatContact, ContactList},
USER,
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ContactFilter {
    #[default]
    All,
    Active,
    Pending,
}

/// Main chat page showing contacts list.
#[component]
pub fn ChatList() -> Element {
    let mut contacts = use_signal(Vec::<ChatContact>::new);
    let mut show_add = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut filter = use_signal(ContactFilter::default);

    let username_memo = use_memo(move || {
        USER.read().as_ref().map(|u| u.username().to_string())
    });

    // Load contacts when identity changes or after add-contact dialog closes
    use_resource(move || async move {
        // Subscribe to show_add so contacts reload when the dialog closes
        let adding = show_add();
        if adding {
            return;
        }
        let Some(username) = username_memo() else {
            return;
        };
        match ContactList::load_local(username.as_bytes()).await {
            Ok(list) => contacts.set(list.contacts),
            Err(e) => error.set(Some(format!("Failed to load contacts: {e}"))),
        }
    });

    let filtered = use_memo(move || {
        let f = filter();
        // Clone once, then filter by reference to avoid unnecessary cloning during iteration
        let contacts_vec: Vec<_> = contacts.read().clone();
        contacts_vec
            .into_iter()
            .filter(|c| match f {
                ContactFilter::All => true,
                ContactFilter::Active => !c.conversation_record_key.is_empty(),
                ContactFilter::Pending => c.conversation_record_key.is_empty(),
            })
            .collect::<Vec<_>>()
    });

    rsx! {
        CenteredPage {
            div { class: "w-full max-w-md text-xs",
                div { class: "flex items-center justify-between mb-4",
                    h1 { class: "text-base font-bold", "Chat" }
button {
class: "btn btn-secondary btn-sm",
                        onclick: move |_| show_add.set(true),
                        span { class: "icon-[line-md--person-add-twotone] size-4" }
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

                div { class: "filter mb-3",
                    input {
                        r#type: "radio",
                        name: "contact-filter",
                        class: "btn btn-sm filter-reset",
                        "aria-label": "All",
                        checked: filter() == ContactFilter::All,
                        onchange: move |_| filter.set(ContactFilter::All),
                    }
                    input {
                        r#type: "radio",
                        name: "contact-filter",
                        class: "btn btn-sm",
                        "aria-label": "Active",
                        checked: filter() == ContactFilter::Active,
                        onchange: move |_| filter.set(ContactFilter::Active),
                    }
                    input {
                        r#type: "radio",
                        name: "contact-filter",
                        class: "btn btn-sm",
                        "aria-label": "Pending",
                        checked: filter() == ContactFilter::Pending,
                        onchange: move |_| filter.set(ContactFilter::Pending),
                    }
                }

                if filtered.read().is_empty() {
                    div { class: "text-center py-8 text-base-content/50",
                        p { "No contacts yet." }
                        p { class: "text-sm mt-2", "Share your QR code to connect with someone." }
                    }
                } else {
                    div { class: "space-y-1",
                        for contact in filtered.read().iter() {
                            {
                                let conv_key = &contact.conversation_record_key;
                                rsx! {
                                    a {
                                        key: "{contact.id}",
                                        class: "flex items-center gap-3 p-3 rounded-btn hover:bg-base-200 transition-colors cursor-pointer",
                                        href: if conv_key.is_empty() { "#" } else { "/chat/{conv_key}" },
                                        div { class: "avatar placeholder",
                                            div { class: "bg-primary text-primary-content rounded-full w-10",
                                                span { class: "text-sm font-bold",
                                                    "{contact.display_name.chars().next().unwrap_or('?')}"
                                                }
                                            }
                                        }
                                        div { class: "flex-1 min-w-0",
                                            p { class: "font-semibold truncate", "{contact.display_name}" }
                                            p { class: "text-base-content/50 truncate text-sm",
                                                "@{contact.username}"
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
