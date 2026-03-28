use crate::models::chat::{ChatMessage, ChatMessageList, ConversationEntry, ConversationIndex};

#[test]
fn test_batch_add_messages() {
    // Test that adding multiple messages at once works correctly
    let mut message_list = ChatMessageList::default();

    // Create multiple messages
    let messages: Vec<ChatMessage> = (0..5)
        .map(|i| ChatMessage::new_text("user", &format!("Message {}", i)))
        .collect();

    // Add them all at once
    message_list.add_messages(messages);

    assert_eq!(message_list.messages.len(), 5);
    // Verify they're sorted by timestamp
    for i in 0..4 {
        assert!(message_list.messages[i].timestamp <= message_list.messages[i + 1].timestamp);
    }
}

#[test]
fn test_batch_add_conversation_entries() {
    // Test that adding multiple conversation entries at once works correctly
    let mut conversation_index = ConversationIndex::default();

    // Create multiple conversation entries
    let entries: Vec<ConversationEntry> = (0..5)
        .map(|i| {
            ConversationEntry::new(
                &format!("key{}", i),
                &format!("user{}", i),
                &format!("Conversation {}", i),
                crate::models::chat::ConversationType::Direct,
            )
        })
        .collect();

    // Add them all at once
    conversation_index.add_entries(entries);

    assert_eq!(conversation_index.conversations.len(), 5);
}

#[test]
fn test_batch_add_messages_duplicate_prevention() {
    // Test that duplicate messages are not added when batching
    let mut message_list = ChatMessageList::default();
    let msg = ChatMessage::new_text("user", "Hello");

    // Try to add the same message multiple times in a batch
    let messages = vec![msg.clone(), msg.clone(), msg];
    message_list.add_messages(messages);

    assert_eq!(message_list.messages.len(), 1);
}

#[test]
fn test_batch_add_conversation_entries_duplicate_prevention() {
    // Test that duplicate conversation entries are not added when batching
    let mut conversation_index = ConversationIndex::default();
    let entry = ConversationEntry::new(
        "key1",
        "user1",
        "Conversation 1",
        crate::models::chat::ConversationType::Direct,
    );

    // Try to add the same entry multiple times in a batch
    let entries = vec![entry.clone(), entry.clone(), entry];
    conversation_index.add_entries(entries);

    assert_eq!(conversation_index.conversations.len(), 1);
}

#[test]
fn test_mixed_batch_and_single_additions() {
    // Test mixing batch and single additions
    let mut message_list = ChatMessageList::default();

    // Add a single message
    let msg1 = ChatMessage::new_text("user", "First");
    message_list.add_message(msg1);

    // Add multiple messages
    let messages = vec![
        ChatMessage::new_text("user", "Second"),
        ChatMessage::new_text("user", "Third"),
    ];
    message_list.add_messages(messages);

    // Add another single message
    let msg2 = ChatMessage::new_text("user", "Fourth");
    message_list.add_message(msg2);

    assert_eq!(message_list.messages.len(), 4);
    // Verify they're sorted by timestamp
    for i in 0..3 {
        assert!(message_list.messages[i].timestamp <= message_list.messages[i + 1].timestamp);
    }
}
