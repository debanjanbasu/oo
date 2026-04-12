@0xdf8a2b851534aaa0;

enum OpType {
  profile @0;
  security @1;
  profileAndSecurity @2;
  appState @3;
  directory @4;
  totp @5;
  pointers @6;
  chat @7;
  chatContacts @8;
  createIdentity @9;
  keypair @10;
  reencryptSubkeys @11;
  dictPublish @12;
  convFeedSync @13;
  convManifestSync @14;
  convRosterSync @15;
  convKeyRingSync @16;
  model @17;
  convRecordCreate @18;
  convArchiveSync @19;
  convInviteSignal @20;
}

struct PendingOperation {
	schemaVersion @0 :UInt32 = 1;
	id @1 :UInt64;
	username @2 :Text;
	opType @3 :OpType;
	payload @4 :Data;
	createdAt @5 :Int64;
	sequenceNumber @6 :UInt64;
	attempts @7 :UInt32;
	lastError @8 :Text;
	scheduledAt @9 :UInt64;
	targetKey @10 :Text;
	identityKey @11 :Text;
	modelId @12 :Text;
}
