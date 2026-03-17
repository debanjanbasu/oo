//! Identity-specific DHT sync operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Each identity record has 4 subkeys:
//! 0 – Profile (username, DOB, terms)
//! 1 – Security (PIN hash, biometrics flag)
//! 2 – App state (nav order)
//! 3 – Encrypted keypair blob (already password-encrypted, stored raw)

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        encryption::{app_pepper, crypto_system},
    },
    models::{
        app_state::AppState,
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        user::User,
    },
    veilid::{dht_store, sync_manager, table_store},
};
use anyhow::{Context, Result};
use veilid_core::{DHTSchema, RecordKey, SharedSecret};

use autosurgeon::Hydrate;

const SUBKEY_PROFILE: u32 = 0;
const SUBKEY_SECURITY: u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR: u32 = 3;

const IDENTITY_SUBKEY_COUNT: u16 = 5;

/// Creates a new DFLT(4) identity DHT record and writes initial data.
/// Optimized for initial creation by skipping unnecessary DHT reads.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let schema = DHTSchema::dflt(IDENTITY_SUBKEY_COUNT)?;
    let (key, _owner) = dht_store::create_record(schema).await?;

    // Use optimized writes that skip DHT reads for initial creation
    tokio::try_join!(
        write_profile_initial(key.clone(), user, password_secret),
        write_security_initial(key.clone(), user, password_secret),
        write_app_state_initial(key.clone(), app_state, password_secret),
        write_keypair_blob(key.clone(), user),
    )?;

    dht_store::close_record(key.clone()).await?;
    Ok(key)
}

/// Optimized profile write for initial creation (skips DHT read).
async fn write_profile_initial(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let profile = SyncProfile {
        username: user.username().to_string(),
        dob: user.dob_yyyymmdd(),
        terms_accepted: user.terms_accepted(),
    };
    // Skip loading existing data - we know it doesn't exist for initial creation
    let bytes = reconcile_to_automerge(None, &profile)?;
    dht_store::store(key, SUBKEY_PROFILE, &bytes, secret).await
}

/// Optimized security write for initial creation (skips DHT read).
async fn write_security_initial(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let security = SyncSecurity {
        pin_hash: user.pin_hash().as_bytes().to_vec(),
        biometrics_enabled: user.biometrics_enabled(),
    };
    // Skip loading existing data - we know it doesn't exist for initial creation
    let bytes = reconcile_to_automerge(None, &security)?;
    dht_store::store(key, SUBKEY_SECURITY, &bytes, secret).await
}

/// Optimized app state write for initial creation (skips DHT read).
async fn write_app_state_initial(
    key: RecordKey,
    app_state: &AppState,
    secret: &SharedSecret,
) -> Result<()> {
    let sync_state = SyncAppState {
        nav_order: app_state
            .nav_bar_items
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
    };
    // Skip loading existing data - we know it doesn't exist for initial creation
    let bytes = reconcile_to_automerge(None, &sync_state)?;
    dht_store::store(key, SUBKEY_APP_STATE, &bytes, secret).await
}

/// Pulls identity from DHT and returns merged sync data.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState)> {
    sync_manager::with_record(dht_key, None, |key| async move {
        let (profile, security, app_state) = tokio::try_join!(
            read_sync_data::<SyncProfile>(key.clone(), SUBKEY_PROFILE, password_secret),
            read_sync_data::<SyncSecurity>(key.clone(), SUBKEY_SECURITY, password_secret),
            read_sync_data::<SyncAppState>(key, SUBKEY_APP_STATE, password_secret),
        )?;
        Ok((profile, security, app_state))
    })
    .await
}

/// Syncs only the profile subkey to DHT with proper record management.
pub async fn sync_profile(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        write_profile(key, user, password_secret).await
    })
    .await
}

/// Syncs only the security subkey to DHT with proper record management.
pub async fn sync_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        write_security(key, user, password_secret).await
    })
    .await
}

/// Derives a `SharedSecret` from a password hash for DHT encryption.
pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    crypto_system!(crypto);
    let pepper = app_pepper()?;
    Ok(crypto.derive_shared_secret(password_hash, pepper)?)
}

async fn read_sync_data<T: Hydrate>(
    key: RecordKey,
    subkey: u32,
    secret: &SharedSecret,
) -> Result<T> {
    let bytes = sync_manager::read_subkey(key, subkey, secret).await?;
    from_automerge(&bytes)
}

async fn write_profile(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let profile = SyncProfile {
        username: user.username().to_string(),
        dob: user.dob_yyyymmdd(),
        terms_accepted: user.terms_accepted(),
    };

    let existing = dht_store::load_opt(key.clone(), SUBKEY_PROFILE, secret, false)
        .await?;

    let bytes = reconcile_to_automerge(existing.as_deref(), &profile)?;
    dht_store::store(key, SUBKEY_PROFILE, &bytes, secret).await
}

async fn write_security(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let security = SyncSecurity {
        pin_hash: user.pin_hash().as_bytes().to_vec(),
        biometrics_enabled: user.biometrics_enabled(),
    };

    let existing = dht_store::load_opt(key.clone(), SUBKEY_SECURITY, secret, false)
        .await?;

    let bytes = reconcile_to_automerge(existing.as_deref(), &security)?;
    dht_store::store(key, SUBKEY_SECURITY, &bytes, secret).await
}

async fn write_keypair_blob(key: RecordKey, user: &User) -> Result<()> {
    let nonce_len = u32::try_from(user.nonce().len())
        .context("nonce length overflow")?;
    let mut blob = Vec::with_capacity(4 + user.nonce().len() + user.keypair_encrypted().len());
    blob.extend_from_slice(&nonce_len.to_le_bytes());
    blob.extend_from_slice(user.nonce());
    blob.extend_from_slice(user.keypair_encrypted());
    dht_store::store_unencrypted(key, SUBKEY_KEYPAIR, &blob).await
}

// ── Username directory ───────────────────────────────────────────────

const DIR_TABLE: &str = "oo_directory";
const DIR_TABLE_COLS: u32 = 1;

/// Creates a DFLT(1) directory record mapping username to the identity DHT key.
pub async fn create_directory_entry(username: &str, identity_key: &RecordKey) -> Result<()> {
    let schema = DHTSchema::dflt(1)?;
    let (dir_key, _owner) = dht_store::create_record(schema).await?;

    let value = identity_key.to_string().into_bytes();
    dht_store::store_unencrypted(dir_key.clone(), 0, &value).await?;
    dht_store::close_record(dir_key.clone()).await?;

    table_store::store(
        DIR_TABLE,
        DIR_TABLE_COLS,
        0,
        username.as_bytes(),
        dir_key.to_string().as_bytes(),
    )
    .await?;
    Ok(())
}
