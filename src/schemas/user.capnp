@0xdf8a2b851534999e;

struct User {
  username @0 :Text;
  keyPair @1 :Data;
  dhtKey @2 :Data;
  dob @3 :Int64;           # Unix timestamp
  pin @4 :Text;            # String to preserve leading zeros
  termsAccepted @5 :Bool;
  biometricsEnabled @6 :Bool;
}
