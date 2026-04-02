@0xc7e8a2b4d1f63905;

enum DeliveryState {
  pending @0;
  delivered @1;
  read @2;
}

struct ChatMessage {
  id @0 :Text;
  senderUsername @1 :Text;
  content @2 :Text;
  timestamp @3 :UInt64;
  delivery @4 :DeliveryState;
  readAt @5 :UInt64;
}

struct ChatMessageList {
    schemaVersion @0 :UInt32 = 1;
    messages @1 :List(ChatMessage);
    lastUpdated @2 :UInt64;
}

enum ContactStatus {
    pending @0;
    active @1;
    blocked @2;
}

struct ChatContact {
    id @0 :Text;
    username @1 :Text;
    dhtKey @2 :Text;
    displayName @3 :Text;
    conversationRecordKey @4 :Text;
    status @5 :ContactStatus;
    addedAt @6 :UInt64;
    updatedAt @7 :UInt64;
}

struct ChatContactList {
    schemaVersion @0 :UInt32 = 1;
    contacts @1 :List(ChatContact);
    lastUpdated @2 :UInt64;
}

struct ConversationMeta {
    title @0 :Text;
    participants @1 :List(Text);
    createdAt @2 :UInt64;
    lastMessageAt @3 :UInt64;
    typingAt @4 :UInt64;
    readUpTo @5 :UInt64;
    readAt @6 :UInt64;
}

struct ConversationIndex {
    schemaVersion @0 :UInt32 = 1;
    conversations @1 :List(ConversationEntry);
    lastUpdated @2 :UInt64;
}

struct ConversationEntry {
    conversationRecordKey @0 :Text;
    contactUsername @1 :Text;
    title @2 :Text;
    lastMessagePreview @3 :Text;
    lastMessageAt @4 :UInt64;
    unreadCount @5 :UInt32;
}
