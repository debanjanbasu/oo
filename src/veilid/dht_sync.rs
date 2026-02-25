//! Identity-specific DHT sync layer built on top of `dht_store`.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Each identity record has 4 subkeys:
//!   0 – Profile (username, DOB, terms)
//!   1 – Security (PIN hash, biometrics flag)
//!   2 – App state (nav order)
//!   3 – Encrypted keypair blob (already password-encrypted, stored raw)

use crate::{
    helpers::encryption::crypto_system,
    models::{
        app_state::AppState,
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        user::User,
    },
    veilid::dht_store,
};
use anyhow::{Context, Result};
use automerge::AutoCommit;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

const SUBKEY_PROFILE: u32 = 0;
const SUBKEY_SECURITY: u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR: u32 = 3;

/// Opens a DHT record, runs `f`, then always closes it — even on error.
async fn with_record<F, Fut, T>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    f: F,
) -> Result<T>
where
    F: FnOnce(RecordKey) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let _ = dht_store::open_record(key.clone(), keypair).await?;
    let result = f(key.clone()).await;
    dht_store::close_record(key).await?;
    result
}

/// Creates a new DFLT(4) identity DHT record and writes initial data.
/// Returns the `RecordKey` to be persisted on the `User`.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let schema = DHTSchema::dflt(4)?;
    let (key, _owner) = dht_store::create_record(schema).await?;

    write_profile(key.clone(), user, password_secret).await?;
    write_security(key.clone(), user, password_secret).await?;
    write_app_state(key.clone(), app_state, password_secret).await?;
    write_keypair_blob(key.clone(), user).await?;

    dht_store::close_record(key.clone()).await?;
    Ok(key)
}

/// Pushes local user state to DHT (all subkeys).
pub async fn sync_to_dht(
    dht_key: RecordKey,
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone().context("keypair not decrypted")?;
    with_record(dht_key, Some(keypair), |key| async move {
        write_profile(key.clone(), user, password_secret).await?;
        write_security(key.clone(), user, password_secret).await?;
        write_app_state(key.clone(), app_state, password_secret).await?;
        write_keypair_blob(key, user).await
    })
    .await
}

/// Pulls identity from DHT and returns merged sync data.
/// Used during new-device pairing after obtaining the keypair.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState)> {
    with_record(dht_key, None, |key| async move {
        let profile =
            read_subkey::<SyncProfile>(key.clone(), SUBKEY_PROFILE, password_secret).await?;
        let security =
            read_subkey::<SyncSecurity>(key.clone(), SUBKEY_SECURITY, password_secret).await?;
        let app_state =
            read_subkey::<SyncAppState>(key, SUBKEY_APP_STATE, password_secret).await?;
        Ok((profile, security, app_state))
    })
    .await
}

/// Reads the raw encrypted keypair blob from DHT subkey 3.
pub async fn read_keypair_blob(dht_key: RecordKey) -> Result<Option<Vec<u8>>> {
    with_record(dht_key, None, |key| async move {
        dht_store::load_unencrypted_opt(key, SUBKEY_KEYPAIR, true).await
    })
    .await
}

/// Syncs a single subkey to DHT using the user's keypair.
async fn sync_single_subkey<F, Fut>(
    dht_key: RecordKey,
    user: &User,
    f: F,
) -> Result<()>
where
    F: FnOnce(RecordKey) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    let keypair = user.keypair.clone().context("keypair not decrypted")?;
    with_record(dht_key, Some(keypair), f).await
}

/// Syncs only the profile subkey to DHT.
pub async fn sync_profile(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    sync_single_subkey(dht_key, user, |key| async move {
        write_profile(key, user, password_secret).await
    })
    .await
}

/// Syncs only the security subkey to DHT.
pub async fn sync_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    sync_single_subkey(dht_key, user, |key| async move {
        write_security(key, user, password_secret).await
    })
    .await
}

/// Syncs only the app state subkey to DHT.
pub async fn sync_app_state(
    dht_key: RecordKey,
    app_state: &AppState,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone().context("keypair not decrypted")?;
    with_record(dht_key, Some(keypair), |key| async move {
        write_app_state(key, app_state, password_secret).await
    })
    .await
}

// ── Internal helpers ─────────────────────────────────────────────────

/// Serializes a `Reconcile` value into an automerge document and returns packed bytes.
fn to_automerge<T: Reconcile>(value: &T) -> Result<Vec<u8>> {
    let mut doc = AutoCommit::new();
    autosurgeon::reconcile(&mut doc, value)?;
    Ok(doc.save())
}

/// Deserializes packed automerge bytes into a `Hydrate` value.
fn from_automerge<T: Hydrate>(bytes: &[u8]) -> Result<T> {
    let doc = AutoCommit::load(bytes)?;
    Ok(autosurgeon::hydrate(&doc)?)
}

/// Reads a subkey, decrypts, and deserializes from automerge.
async fn read_subkey<T: Hydrate>(
    key: RecordKey,
    subkey: u32,
    secret: &SharedSecret,
) -> Result<T> {
    let bytes = dht_store::load_opt(key, subkey, secret, true)
        .await?
        .context("subkey not found on DHT")?;
    from_automerge(&bytes)
}

async fn write_profile(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let profile = SyncProfile {
        username: user.username().to_string(),
        dob: user.dob_yyyymmdd(),
        terms_accepted: user.terms_accepted(),
    };
    let bytes = to_automerge(&profile)?;
    dht_store::store(key, SUBKEY_PROFILE, &bytes, secret).await
}

async fn write_security(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let security = SyncSecurity {
        pin_hash: user.pin().as_bytes().to_vec(),
        biometrics_enabled: user.biometrics_enabled(),
    };
    let bytes = to_automerge(&security)?;
    dht_store::store(key, SUBKEY_SECURITY, &bytes, secret).await
}

async fn write_app_state(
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
    let bytes = to_automerge(&sync_state)?;
    dht_store::store(key, SUBKEY_APP_STATE, &bytes, secret).await
}

/// Writes the encrypted keypair blob (already AEAD-encrypted by signup).
/// Only compressed, not re-encrypted — it's already password-protected.
async fn write_keypair_blob(key: RecordKey, user: &User) -> Result<()> {
    // Build the blob: nonce_len(u32) + nonce + ciphertext
    let nonce_len = u32::try_from(user.nonce().len()).unwrap_or(0);
    let mut blob = Vec::with_capacity(4 + user.nonce().len() + user.keypair_encrypted().len());
    blob.extend_from_slice(&nonce_len.to_le_bytes());
    blob.extend_from_slice(user.nonce());
    blob.extend_from_slice(user.keypair_encrypted());
    dht_store::store_unencrypted(key, SUBKEY_KEYPAIR, &blob).await
}

/// Derives a `SharedSecret` from a password hash for DHT encryption.
pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    crypto_system!(crypto);
    let pepper = crate::helpers::encryption::app_pepper()?;
    Ok(crypto.derive_shared_secret(password_hash, pepper)?)
}

// ── Username directory ───────────────────────────────────────────────

/// Creates a DFLT(1) directory record mapping username to the identity DHT key.
/// The directory key is deterministic: `hash(username + pepper)`.
pub async fn create_directory_entry(username: &str, identity_key: &RecordKey) -> Result<()> {
    let schema = DHTSchema::dflt(1)?;
    let (dir_key, _owner) = dht_store::create_record(schema).await?;

    let value = identity_key.to_string().into_bytes();
    dht_store::store_unencrypted(dir_key.clone(), 0, &value).await?;
    dht_store::close_record(dir_key.clone()).await?;

    crate::veilid::table_store::store(
        DIR_TABLE,
        DIR_TABLE_COLS,
        0,
        username.as_bytes(),
        dir_key.to_string().as_bytes(),
    )
    .await?;
    Ok(())
}

const DIR_TABLE: &str = "oo_directory";
const DIR_TABLE_COLS: u32 = 1;
