@0xc7e8a2b4d1f63905;

enum MessageType {
  text @0;
  system @1;
}

enum DeliveryState {
  pending @0;
  delivered @1;
  read @2;
}

struct ChatMessage {
  id @0 :Text;
  senderUsername @1 :Text;
  content @2 :Text;
  messageType @3 :MessageType;
  timestamp @4 :UInt64;
  delivery @5 :DeliveryState;
  readAt @6 :UInt64; # Legacy field for backward compat - will be 0 if delivery != read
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

enum ConversationType {
    direct @0;
    group @1;
}

struct ConversationMeta {
    conversationType @0 :ConversationType;
    title @1 :Text;
    participants @2 :List(Text);
    createdAt @3 :UInt64;
    lastMessageAt @4 :UInt64;
}

enum MemberRole {
    owner @0;
    admin @1;
    member @2;
}

struct GroupMember {
    username @0 :Text;
    dhtKey @1 :Text;
    role @2 :MemberRole;
}

struct GroupMembership {
    title @0 :Text;
    members @1 :List(GroupMember);
    createdBy @2 :Text;
    createdAt @3 :UInt64;
}

struct ConversationIndex {
    schemaVersion @0 :UInt32 = 1;
    conversations @1 :List(ConversationEntry);
    lastUpdated @2 :UInt64;
}

struct ConversationEntry {
    conversationRecordKey @0 :Text;
    contactUsername @1 :Text;
    conversationType @2 :ConversationType;
    title @3 :Text;
    lastMessagePreview @4 :Text;
    lastMessageAt @5 :UInt64;
    unreadCount @6 :UInt32;
}

struct ContactShare {
    username @0 :Text;
    dhtKey @1 :Text;
    displayName @2 :Text;
}
