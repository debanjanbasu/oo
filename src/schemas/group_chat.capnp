@0xa1b2c3d4e5f67890;

enum ConversationKind {
  direct @0;
  group @1;
}

enum MemberRole {
  owner @0;
  admin @1;
  member @2;
}

enum MemberStatus {
  invited @0;
  active @1;
  removed @2;
  left @3;
}

enum MessageKind {
  text @0;
  system @1;
}

struct ConversationManifest {
  schemaVersion @0 :UInt32 = 1;
  title @1 :Text;
  kind @2 :ConversationKind;
  ownerIdentityKey @3 :Text;
  createdAt @4 :UInt64;
}

struct MemberEntry {
  username @0 :Text;
  identityKey @1 :Text;
  role @2 :MemberRole;
  status @3 :MemberStatus;
  joinedAt @4 :UInt64;
  acceptedSeqEnd @5 :UInt64;
}

struct ConversationRoster {
  schemaVersion @0 :UInt32 = 1;
  members @1 :List(MemberEntry);
  lastUpdated @2 :UInt64;
}

struct KeyRingEntry {
  identityKey @0 :Text;
  wrappedKey @1 :Data;
}

struct ConversationKeyRing {
  schemaVersion @0 :UInt32 = 1;
  ownerIdentityKey @1 :Text;
  entries @2 :List(KeyRingEntry);
}

struct ParticipantFeedMeta {
  schemaVersion @0 :UInt32 = 1;
  lastSeq @1 :UInt64;
  lastMessageAt @2 :UInt64;
}

struct FeedMessage {
  seq @0 :UInt64;
  senderUsername @1 :Text;
  content @2 :Text;
  timestamp @3 :UInt64;
  kind @4 :MessageKind;
}

struct MessagePage {
  schemaVersion @0 :UInt32 = 1;
  messages @1 :List(FeedMessage);
  prevPageKey @2 :Text;
  pageSeqStart @3 :UInt64;
  pageSeqEnd @4 :UInt64;
}
