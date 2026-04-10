use crate::{
    chat::feed::{FeedMessage, MessagePage},
    helpers::sync::automerge::from_automerge,
};

pub(super) fn collect_sorted_messages(pages: Vec<Option<Vec<u8>>>) -> Vec<FeedMessage> {
    let mut messages = Vec::new();
    for raw in pages.into_iter().flatten() {
        if let Ok(page) = from_automerge::<MessagePage>(&raw) {
            messages.extend(page.messages);
        }
    }
    messages.sort_by_key(|m| m.timestamp);
    messages
}
