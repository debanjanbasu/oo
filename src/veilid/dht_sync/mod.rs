//! Identity-specific DHT sync operations and chat record management.

mod chat_records;
mod identity;

pub use chat_records::{
    create_manifest_record, create_participant_feed, load_feed_meta, load_manifest, load_roster,
    update_roster_feed_key, write_feed_meta,
};
pub use identity::{
    create_directory_entry, create_identity_record, derive_dht_secret, reencrypt_subkeys,
    resolve_child_key_for, sync_from_dht, sync_profile_and_security, sync_subkey,
    write_keypair_blob,
};
