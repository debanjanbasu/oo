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
}

struct PendingOperation {
	id @0 :UInt64;
	username @1 :Text;
	opType @2 :OpType;
	payload @3 :Data;
	createdAt @4 :Int64;
	sequenceNumber @5 :UInt64;
	attempts @6 :UInt32;
	lastError @7 :Text;
	scheduledAt @8 :UInt64;
	schemaVersion @9 :UInt32 = 1;
}
