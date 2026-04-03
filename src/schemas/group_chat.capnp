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
  feedKey @2 :Text;
  role @3 :MemberRole;
  status @4 :MemberStatus;
  joinedAt @5 :UInt64;
  acceptedSeqEnd @6 :UInt64;
}

struct ConversationRoster {
  schemaVersion @0 :UInt32 = 1;
  members @1 :List(MemberEntry);
  lastUpdated @2 :UInt64;
}

struct ParticipantFeedMeta {
  schemaVersion @0 :UInt32 = 1;
  lastSeq @1 :UInt64;
  headPageKey @2 :Text;
  lastMessageAt @3 :UInt64;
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
