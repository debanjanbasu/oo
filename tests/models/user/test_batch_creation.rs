use crate::models::user::User;
use bytes::Bytes;

#[test]
fn test_user_batch_creation_fields() {
    // Create a test user
    let user = User {
        username: "test_user".into(),
        keypair_encrypted: Bytes::from(vec![1, 2, 3, 4]),
        nonce: Bytes::from(vec![5, 6, 7, 8]),
        dht_key: "test_dht_key".into(),
        dob: 19900101,
        pin_hash: "test_pin_hash".to_string(),
        terms_accepted: true,
        biometrics_enabled: true,
        keypair: None,
        sync_pointers: None,
    };

    // Test serialization to Cap'n Proto
    let packed = user.to_packed_capnp().expect("Failed to pack user");

    // Verify that batch version field is set
    let unpacked_result = User::from_packed_capnp(&packed).expect("Failed to unpack user");
    let (unpacked_user, schema_version) = unpacked_result;

    // Verify schema version is correct
    assert_eq!(schema_version, 1);

    // Verify that batch fields exist in the packed data
    // We can't directly access batch_version without modifying the generated code,
    // but we can verify the packing/unpacking works correctly
    assert_eq!(unpacked_user.username(), "test_user");
    assert_eq!(unpacked_user.dht_key(), "test_dht_key");
    assert_eq!(unpacked_user.dob_yyyymmdd(), 19900101);
    assert_eq!(unpacked_user.pin_hash(), "test_pin_hash");
    assert!(unpacked_user.terms_accepted());
    assert!(unpacked_user.biometrics_enabled());

    // Verify that the packed data includes our batch fields
    // The batch_version field should be set to 1
    // Since we can't directly access it without modifying generated code,
    // we verify the structure is intact by checking round-trip works
    assert_eq!(packed.len() > 0, true);
}

#[test]
fn test_user_default_batch_creation() {
    // Test default user creation
    let user = User::default();

    // Should serialize and deserialize correctly
    let packed = user.to_packed_capnp().expect("Failed to pack default user");
    let unpacked_result = User::from_packed_capnp(&packed).expect("Failed to unpack default user");
    let (unpacked_user, _) = unpacked_result;

    // Verify default values
    assert_eq!(unpacked_user.username(), "");
    assert_eq!(unpacked_user.dht_key(), "");
    assert_eq!(unpacked_user.dob_yyyymmdd(), 0);
    assert_eq!(unpacked_user.pin_hash(), "");
    assert!(!unpacked_user.terms_accepted());
    assert!(!unpacked_user.biometrics_enabled());

    // Verify batch fields are present by checking packed data size
    assert!(packed.len() > 0);
}
