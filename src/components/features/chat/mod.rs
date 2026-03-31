//! Chat feature: contacts list and conversation views.

pub mod add_contact;
pub mod chat_list;
pub mod conversation_view;

use dioxus::prelude::*;

use chat_list::ChatList;
use conversation_view::ConversationView;

/// Chat page — shows contacts list or a specific conversation.
#[component]
pub fn Chat() -> Element {
    rsx! {
        ChatList {}
    }
}

/// Conversation page — shows messages for a specific conversation.
#[component]
pub fn ChatConversation(conversation_key: String) -> Element {
    rsx! {
        ConversationView { conversation_key }
    }
}
