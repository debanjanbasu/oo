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

#[cfg(test)]
mod tests {
    use crate::{
        chat::feed::{FeedMessage, MessageKind, MessagePage},
        helpers::sync::automerge::reconcile_to_automerge,
    };

    use super::collect_sorted_messages;

    fn message(seq: u64, timestamp: u64, content: &str) -> FeedMessage {
        FeedMessage {
            seq,
            sender_username: "alice".to_owned(),
            content: content.to_owned(),
            timestamp,
            kind: MessageKind::Text,
        }
    }

    fn encode_page(page: &MessagePage) -> Vec<u8> {
        let encoded = reconcile_to_automerge(None, page);
        assert!(encoded.is_ok());
        encoded.unwrap_or_default()
    }

    #[test]
    fn collects_and_sorts_messages_across_pages() {
        let mut page_a = MessagePage::default();
        page_a.add_message(message(4, 400, "fourth"));

        let mut page_b = MessagePage::default();
        page_b.add_message(message(1, 100, "first"));
        page_b.add_message(message(3, 300, "third"));

        let mut page_c = MessagePage::default();
        page_c.add_message(message(2, 200, "second"));

        let output = collect_sorted_messages(vec![
            Some(encode_page(&page_a)),
            Some(encode_page(&page_b)),
            Some(encode_page(&page_c)),
        ]);

        let timestamps: Vec<u64> = output.iter().map(|m| m.timestamp).collect();
        assert_eq!(timestamps, vec![100, 200, 300, 400]);
    }

    #[test]
    fn ignores_invalid_message_pages() {
        let mut valid_page = MessagePage::default();
        valid_page.add_message(message(1, 50, "ok"));

        let output = collect_sorted_messages(vec![Some(vec![0xFF, 0xAA]), Some(encode_page(&valid_page))]);

        assert_eq!(output.len(), 1);
        assert_eq!(output[0].content, "ok");
        assert_eq!(output[0].timestamp, 50);
    }
}
