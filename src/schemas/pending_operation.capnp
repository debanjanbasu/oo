@0xdf8a2b851534aaa0;

enum OpType {
  profile @0;
  security @1;
  appState @2;
  directory @3;
  totp @4;
  pointers @5;
  chat @6;
  chatContacts @7;
  createIdentity @8;
  keypair @9;
  reencryptSubkeys @10;
  dictPublish @11;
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
}
