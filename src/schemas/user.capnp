@0xdf8a2b851534999e;

struct EncryptedBlob {
  ciphertext @0 :Data;
  nonce @1 :Data;
}

struct User {
  username @0 :Text;
  keyPair @1 :EncryptedBlob;
  dhtKey @2 :Text;
  dob @3 :Int32;           # YYYYMMDD integer
  pinHash @4 :Text;        # Argon2 PHC string
  termsAccepted @5 :Bool;
  biometricsEnabled @6 :Bool;
  schemaVersion @7 :UInt32 = 1;
}
