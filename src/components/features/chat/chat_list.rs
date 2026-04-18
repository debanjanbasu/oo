//! Chat contacts list with add contact flow.

use dioxus::prelude::*;

use std::{collections::HashMap, sync::Arc};

use crate::{
    USER,
    chat::{
        chat_helpers::retry_pending_contact,
        contact::{ChatContact, ContactList},
        conversation::{self, ConversationIndex},
        invite::{PENDING_INVITES, accept_pending_invite_by_key, reject_pending_invite_by_key},
    },
    components::{features::chat::add_contact::AddContact, shared::CenteredPage},
    helpers::spawn,
    router::Route,
    storage::{background_errors::report_nonfatal, store_trait},
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum ContactFilter {
    #[default]
    All,
    Active,
    Pending,
}

const fn matches_filter(contact: &ChatContact, filter: ContactFilter) -> bool {
    match filter {
        ContactFilter::All => true,
        ContactFilter::Active => !contact.conversation_record_key.is_empty(),
        ContactFilter::Pending => contact.conversation_record_key.is_empty(),
    }
}

type ConversationMetaLookup = Arc<HashMap<String, (Option<String>, u32)>>;

/// C-S2: shared avatar bubble used by both pending and active contact rows.
#[component]
fn ContactAvatar(display_name: String) -> Element {
    let initial = display_name.chars().next().unwrap_or('?');
    rsx! {
        div { class: "avatar placeholder",
            div { class: "bg-primary text-primary-content rounded-full w-10",
                span { "{initial}" }
            }
        }
    }
}

/// Main chat page showing contacts list.
#[component]
pub fn ChatList() -> Element {
    let mut contacts = use_signal(Vec::<ChatContact>::new);
    let mut conv_meta_lookup = use_signal(ConversationMetaLookup::default);
    let mut show_add = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut filter = use_signal(ContactFilter::default);
    let mut invite_error_key = use_signal(|| None::<String>);
    let mut accepting_invite_key = use_signal(|| None::<String>);

    let account_id_memo =
        use_memo(move || USER.read().as_ref().map(crate::user::User::account_id_arc));

    let mut reload_trigger = use_signal(|| 0u32);
    let mut retrying_key = use_signal(|| None::<String>);

    // Dedicated list-visible invalidation token. Bumped only when
    // `ConversationIndex` entry fields that affect previews/unread/order change.
    let list_version = use_memo(conversation::conversation_list_version);

    // Load contacts when identity changes, after add-contact dialog closes,
    // or when list-visible conversation index data changes.
    use_resource(move || async move {
        reload_trigger();
        list_version();
        let Some(account_id) = account_id_memo() else {
            return;
        };
        let (contacts_result, conversations_result) = tokio::join!(
            store_trait::load_local::<ContactList>(account_id.as_bytes()),
            store_trait::load_local::<ConversationIndex>(account_id.as_bytes()),
        );
        let mut load_error = None::<String>;
        match contacts_result {
            Ok(list) => contacts.set(list.contacts.into_values().collect()),
            Err(e) => {
                report_nonfatal("chat.chat_list", "Failed to load contacts", &e);
                load_error = Some(format!("Failed to load contacts: {e}"));
            }
        }
        match conversations_result {
            Ok(index) => {
                let lookup = index
                    .conversations
                    .into_values()
                    .map(|entry| {
                        (
                            entry.conversation_record_key,
                            (
                                (!entry.last_message_preview.is_empty())
                                    .then_some(entry.last_message_preview),
                                entry.unread_count,
                            ),
                        )
                    })
                    .collect();
                conv_meta_lookup.set(Arc::new(lookup));
            }
            Err(e) => {
                report_nonfatal("chat.chat_list", "Failed to load conversations", &e);
                let msg = format!("Failed to load conversations: {e}");
                load_error = Some(match load_error.take() {
                    Some(prev) => format!("{prev}; {msg}"),
                    None => msg,
                });
            }
        }
        error.set(load_error);
        retrying_key.set(None);
    });

    let has_filtered_contacts = use_memo(move || {
        let active_filter = filter();
        contacts
            .read()
            .iter()
            .any(|contact| matches_filter(contact, active_filter))
    });

    let conv_meta = conv_meta_lookup();

    rsx! {
            CenteredPage {
                div { class: "w-full max-w-sm",
                    div { class: "flex items-center justify-between mb-4",
                        h1 { "Chat" }
    button {
    class: "btn btn-sm btn-secondary",
                            onclick: move |_| show_add.set(true),
                            span { class: "icon-[line-md--person-add-twotone]" }
                            "Add Contact"
                        }
                    }

                    if let Some(err) = error() {
                        div { class: "alert alert-error mb-4",
                            span { class: "icon-[line-md--alert-circle-twotone-loop]" }
                            span { "{err}" }
                        }
                    }

                    if show_add() {
                        AddContact {
                            on_close: move |()| {
                                show_add.set(false);
                                reload_trigger += 1;
                            },
                        }
                    }

                    if !PENDING_INVITES.read().is_empty() {
                        div { class: "mb-4 space-y-2",
                            h3 { class: "text-sm font-semibold text-base-content/70", "Pending Invites" }
                            for invite in PENDING_INVITES.read().iter() {
                                {
                                    let is_accepting = accepting_invite_key()
                                        .as_ref()
                                        .is_some_and(|key| *key == invite.manifest_key_str);
                                    rsx! {
                                        div {
                                            key: "{invite.manifest_key_str}",
                                            class: "flex items-center gap-3 p-3 rounded-btn bg-base-200",
                                            div { class: "avatar placeholder",
                                                div { class: "bg-accent text-accent-content rounded-full w-10",
                                                    span { class: "icon-[line-md--account]" }
                                                }
                                            }
                                            div { class: "flex-1 min-w-0",
                                                p { class: "truncate text-sm", "Unknown sender" }
                                                p { class: "text-xs text-base-content/50 truncate",
                                                    "{crate::helpers::time::format_local_ymdhm_from_millis(invite.received_at)}"
                                                }
                                            }
                                            button {
                                                class: "btn btn-xs btn-success",
                                                disabled: is_accepting,
                                                onclick: {
                                                    let key = invite.manifest_key_str.clone();
                                                    move |_| {
                                                        let key = key.clone();
                                                        invite_error_key.set(None);
                                                        accepting_invite_key.set(Some(key.clone()));
                                                        spawn(async move {
                                                            if let Err(e) = accept_pending_invite_by_key(&key).await {
                                                                report_nonfatal("chat.invite_ui", "Failed to accept invite", &e);
                                                                invite_error_key.set(Some(key.clone()));
                                                            }
                                                            accepting_invite_key.set(None);
                                                        });
                                                    }
                                                },
                                                if is_accepting { "Accepting..." } else { "Accept" }
                                            }
                                            button {
                                                class: "btn btn-xs btn-ghost",
                                                disabled: is_accepting,
                                                onclick: {
                                                    let key = invite.manifest_key_str.clone();
                                                    move |_| reject_pending_invite_by_key(&key)
                                                },
                                                "Dismiss"
                                            }
                                            if invite_error_key().as_ref().is_some_and(|k| *k == invite.manifest_key_str) {
                                                p { class: "text-error text-xs w-full mt-1", "Failed to accept invite. Try again." }
                                            }
                                        }
                                    }
                                }
                            }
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

                    if !has_filtered_contacts() {
                        div { class: "text-center py-8 text-base-content/50",
                            p { "No contacts yet." }
                            p { class: "mt-2", "Share your QR code to connect with someone." }
                        }
                    } else {
                        div { class: "space-y-1",
                            for contact in contacts
                                .read()
                                .iter()
                                .filter(|contact| matches_filter(contact, filter()))
                            {
                                {
                                    let conv_key = contact.conversation_record_key.clone();
                                    let (preview, unread) = conv_meta
                                        .get(&conv_key)
                                        .cloned()
                                        .unwrap_or((None, 0));
                                    if conv_key.is_empty() {
                                        {
                                            let contact_clone = contact.clone();
                                            let is_retrying = retrying_key()
                                                .as_ref()
                                                .is_some_and(|k| k == &contact.dht_key);
                                            rsx! {
                                                div {
                                                    key: "{contact.dht_key}",
                                                    class: "flex items-center gap-3 p-3 rounded-btn bg-base-200",
                                                    class: if is_retrying { "opacity-60" },
                                                    ContactAvatar { display_name: contact.display_name.clone() }
                                                    div { class: "flex-1 min-w-0",
                                                        p { class: "truncate", "{contact.display_name}" }
                                                        p { class: "text-base-content/50 truncate", "@{contact.username}" }
                                                        p { class: "text-xs text-base-content/40", "Conversation setup pending" }
                                                    }
                                                    button {
                                                        class: "btn btn-sm btn-warning",
                                                        r#type: "button",
                                                        disabled: is_retrying,
                                                        onclick: move |_| {
                                                            retrying_key.set(Some(contact_clone.dht_key.clone()));
                                                            retry_pending_contact(&contact_clone);
                                                            reload_trigger += 1;
                                                        },
                                                        if is_retrying {
                                                            span { class: "loading loading-spinner loading-xs" }
                                                            "Retrying…"
                                                        } else {
                                                            span { class: "icon-[line-md--rotate-270]" }
                                                            "Retry"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        rsx! {
                                            Link {
                                                key: "{contact.dht_key}",
                                                class: "flex items-center gap-3 p-3 rounded-btn hover:bg-base-200 transition-colors cursor-pointer",
                                                to: Route::ChatConversation { conversation_key: conv_key },
                                                ContactAvatar { display_name: contact.display_name.clone() }
                                                div { class: "flex-1 min-w-0",
                                                    p { class: "truncate", "{contact.display_name}" }
                                                    if let Some(ref text) = preview {
                                                        p { class: "text-base-content/50 truncate", "{text}" }
                                                    } else {
                                                        p { class: "text-base-content/50 truncate", "@{contact.username}" }
                                                    }
                                                }
                                                if unread > 0 {
                                                    span { class: "badge badge-primary", "{unread}" }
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
}
