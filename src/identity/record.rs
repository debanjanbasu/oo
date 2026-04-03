//! Identity record DHT operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Each identity record uses DFLT(16) with subkeys:
//! 0 – Profile (username, DOB, terms)
//! 1 – Security (PIN hash, biometrics flag)
//! 2 – App state (nav order)
//! 3 – Encrypted keypair blob (already password-encrypted, stored raw)
//! 4 – Pointers to child DHT records (TOTP, future features)
//! 5 – Dictionary metadata (`dict_version`, Automerge CRDT)
//! 6 – Trained dictionary blob (encrypt-only, no dict-compression)
//! 7 – Reserved (formerly structured dictionary)
//! 8 – Active route blob for direct peer signaling (unencrypted)
//! 9–15 – Reserved for future inline data

use std::{collections::HashMap, str::FromStr};

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        encryption::{app_pepper, crypto_system},
        store_lock::lock_store,
        sync::store_trait::{DhtSubkey, DhtSyncableChild, Mergeable},
    },
    identity::models::{ChildPointer, SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
    models::{
        app_state::AppState,
        totp::TotpTokenList,
        user::User,
    },
    compression::codec::CompressionDomain,
    veilid::{store, sync_manager, core::get_veilid_api},
    USER,
};

use anyhow::{Context, Result};
use dioxus::{logger::tracing::{debug, warn}, prelude::ReadableExt};
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

const SUBKEY_PROFILE: u32 = 0;
const SUBKEY_SECURITY: u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR: u32 = 3;
const SUBKEY_POINTERS: u32 = 4;

/// Creates a mapping from username to identity key in the global directory.
pub async fn create_directory_entry(username: &str, key: &RecordKey) -> Result<()> {
    let api = get_veilid_api().await?;
    let table = api.table_store()?.open("oo_directory", 1).await?;
    table.store(0, username.as_bytes(), key.to_string().as_bytes()).await?;
    Ok(())
}

/// Creates the initial DFLT(16) identity record for a new user.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let keypair = user.keypair.as_ref()
        .context("No keypair available for identity creation")?;
    let key = store::create_record_with_keypair(DHTSchema::dflt(16)?, keypair.clone()).await?;

    let profile = SyncProfile::from(user);
    let security = SyncSecurity::from(user);
    let app_state = SyncAppState {
        nav_order: app_state.nav_bar_items.iter().map(|i| i.label.to_string()).collect(),
    };

    // Pre-create child record for TOTP (index 4 registry)
    let (totp_key, _totp_cp, _totp_mig) =
        ensure_child_record(None, TotpTokenList::CHILD_SUBKEYS, keypair)
            .await?;

    let mut pointers = SyncPointers {
        pointers: HashMap::new(),
        dict_version: 1,
    };
    pointers.set_feature_record(TotpTokenList::FEATURE_ID, &totp_key.to_string(), TotpTokenList::CHILD_SUBKEYS);

    tokio::try_join!(
        write_initial(&key, SUBKEY_PROFILE, &profile, password_secret),
        write_initial(&key, SUBKEY_SECURITY, &security, password_secret),
        write_initial(&key, SUBKEY_APP_STATE, &app_state, password_secret),
        write_keypair_blob(&key, user),
        write_initial(&key, SUBKEY_POINTERS, &pointers, password_secret),
    )?;

    // Close the record — create_record leaves it open
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok(key)
}

/// Resolves the child record key for any `DhtSyncableChild` type.
///
/// Creates or migrates the child record as needed, then returns its key.
pub async fn resolve_child_key_for<T: DhtSyncableChild>(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    // Try to get cached pointers if this is the current user
    let (cached_pointers, is_current_user) = {
        let guard = USER.read();
        guard.as_ref().map_or((None, false), |user| {
            if user.dht_key().parse::<RecordKey>().ok().as_ref() == Some(&dht_key) {
                (user.sync_pointers.clone(), true)
            } else {
                (None, false)
            }
        })
    };

    let pointers = if let Some(p) = cached_pointers {
        p
    } else {
        let p = SyncPointers::read_from(dht_key.clone(), secret).await?;
        if is_current_user && let Some(user) = USER.write().as_mut()
            && user.sync_pointers.is_none()
        {
             user.set_sync_pointers(p.clone());
        }
        p
    };
    
    // Check registry first
    if let Some(record_key_str) = pointers.get_feature_record(T::FEATURE_ID)
        && let Ok(key) = RecordKey::from_str(record_key_str)
    {
        return Ok(key);
    }

    let (key, new_cp, migrated) = ensure_child_record(
        T::child_pointer(&pointers),
        T::CHILD_SUBKEYS,
        keypair,
    )
    .await?;

    if migrated {
        // Update local cache if we modified pointers
        let mut updated = pointers;
        let child_cp = ChildPointer {
            key: new_cp.key.clone(),
            subkey_count: new_cp.subkey_count,
        };
        updated.set_feature_record(T::FEATURE_ID, &new_cp.key, T::CHILD_SUBKEYS);
        T::set_child_pointer(&mut updated, new_cp);
        
        updated.write_to(dht_key, Some(keypair.clone()), secret).await?;

        if is_current_user {
            // Re-read USER to avoid overwriting concurrent updates (TOCTOU).
            // SyncPointers is additive — only merge our new child pointer.
            if let Some(user) = USER.write().as_mut() {
                let mut current = user.sync_pointers.clone().unwrap_or(updated);
                current.set_feature_record(T::FEATURE_ID, &child_cp.key, T::CHILD_SUBKEYS);
                T::set_child_pointer(&mut current, child_cp);
                user.set_sync_pointers(current);
            }
        }
    }

    Ok(key)
}

/// Creates, or migrates if needed, a child DHT record.
///
/// The child record is created with `owner` as its keypair so that the same
/// keypair used for identity-level writes can also write to the child.
pub async fn ensure_child_record(
    pointer: Option<&ChildPointer>,
    expected_count: u16,
    owner: &KeyPair,
) -> Result<(RecordKey, ChildPointer, bool)> {
    if let Some(cp) = pointer {
        let key = RecordKey::from_str(&cp.key).context("invalid child record key in pointer")?;
        if cp.subkey_count == expected_count {
            return Ok((key, cp.clone(), false));
        }
        debug!("Migrating child record {} from {} to {} subkeys", cp.key, cp.subkey_count, expected_count);
    }

    let key = store::create_record_with_keypair(
        DHTSchema::dflt(expected_count)?,
        owner.clone(),
    ).await?;

    let cp = ChildPointer {
        key: key.to_string(),
        subkey_count: expected_count,
    };

    // Close the record — create_record_with_keypair leaves it open
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok((key, cp, true))
}

/// Write an automerge document to a subkey for the first time (no DHT read).
pub async fn write_initial<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    subkey: u32,
    data: &T,
    secret: &SharedSecret,
) -> Result<()> {
    let bytes = reconcile_to_automerge(None, data)?;
    store::store(key, subkey, &bytes, secret).await
}

/// Pulls identity from DHT and returns merged sync data including pointers.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState, SyncPointers)> {
    sync_manager::with_record(dht_key, None, |key| async move {
        let (profile_bytes, security_bytes, app_state_bytes, pointers_bytes) = tokio::try_join!(
            async {
                store::load_opt(&key, SUBKEY_PROFILE, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 0 (profile): load failed")
            },
            async {
                store::load_opt(&key, SUBKEY_SECURITY, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 1 (security): load failed")
            },
            async {
                store::load_opt(&key, SUBKEY_APP_STATE, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 2 (app_state): load failed")
            },
            async {
                store::load_opt(&key, SUBKEY_POINTERS, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 4 (pointers): load failed")
            },
        )?;
        let profile: SyncProfile = profile_bytes.as_deref().map_or_else(|| Ok(SyncProfile::default()), from_automerge)?;
        let security: SyncSecurity = security_bytes.as_deref().map_or_else(|| Ok(SyncSecurity::default()), from_automerge)?;
        let app_state: SyncAppState = app_state_bytes.as_deref().map_or_else(|| Ok(SyncAppState::default()), from_automerge)?;
        let pointers: SyncPointers = pointers_bytes.as_deref().map_or_else(|| Ok(SyncPointers::default()), from_automerge)?;
        Ok((profile, security, app_state, pointers))
    })
    .await
}

/// Sync a `DhtSubkey` type to DHT using the trait's `write_to` method.
pub async fn sync_subkey<T: DhtSubkey + for<'a> From<&'a User>>(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    T::from(user)
        .write_to(dht_key, user.keypair.clone(), password_secret)
        .await
}

/// Syncs both profile and security subkeys to DHT sequentially.
pub async fn sync_profile_and_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    sync_subkey::<SyncProfile>(dht_key.clone(), user, password_secret).await?;
    sync_subkey::<SyncSecurity>(dht_key, user, password_secret).await
}

/// Derives a `SharedSecret` from a password hash for DHT encryption.
pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    crypto_system!(crypto);
    let pepper = app_pepper()?;
    Ok(crypto.derive_shared_secret(password_hash, pepper)?)
}

pub async fn write_keypair_blob(key: &RecordKey, user: &User) -> Result<()> {
    let nonce_len = u32::try_from(user.nonce().len()).context("nonce length overflow")?;
    let mut blob = Vec::with_capacity(4 + user.nonce().len() + user.keypair_encrypted().len());
    blob.extend_from_slice(&nonce_len.to_le_bytes());
    blob.extend_from_slice(user.nonce());
    blob.extend_from_slice(user.keypair_encrypted());
    store::store_unencrypted(key, SUBKEY_KEYPAIR, blob).await
}

/// Re-encrypts all AEAD-encrypted DHT subkeys after a password change.
///
/// Subkeys 0 (Profile), 1 (Security), 2 (App State), and 4 (Pointers) are
/// read with `old_secret`, decrypted, then re-encrypted with `new_secret`.
/// Subkey 3 (keypair blob) is handled separately via [`write_keypair_blob`].
pub async fn reencrypt_subkeys(
    dht_key: &RecordKey,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
    user: &User,
) -> Result<()> {
    let old_secret = old_secret.clone();
    let new_secret = new_secret.clone();
    let user = user.clone();
    sync_manager::with_record(dht_key.clone(), user.keypair.clone(), |key| async move {
        for subkey in [SUBKEY_PROFILE, SUBKEY_SECURITY, SUBKEY_APP_STATE, SUBKEY_POINTERS] {
            let Some(raw_bytes) = store::load_opt(
                &key, subkey, &old_secret, true, CompressionDomain::Structured,
            ).await? else {
                continue;
            };
            store::store(&key, subkey, &raw_bytes, &new_secret).await?;
        }

        write_keypair_blob(&key, &user).await?;

        Ok(())
    })
    .await
}

/// Resolves a child record key and pulls-and-merges its data from DHT.
///
/// Shared by the identity watcher (ongoing sync) and device pairing
/// (initial pull). Uses per-key store lock to serialize with concurrent
/// local mutations.
pub async fn pull_and_merge_child<T: DhtSyncableChild + Mergeable>(
    username: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> bool {
    let child_key = match resolve_child_key_for::<T>(user_key.clone(), secret, keypair).await {
        Ok(key) => key,
        Err(e) => {
            warn!("Failed to resolve child key for {}: {e}", std::any::type_name::<T>());
            return false;
        }
    };

    let remote = match T::load_from_dht(child_key, secret).await {
        Ok(r) => r,
        Err(e) => {
            warn!("Failed to load {} from DHT: {e}", std::any::type_name::<T>());
            return false;
        }
    };

    let _guard = lock_store(username.as_bytes()).await;

    let mut local = match T::load_local(username.as_bytes()).await {
        Ok(l) => l,
        Err(e) => {
            warn!("Failed to load local {}: {e}", std::any::type_name::<T>());
            return false;
        }
    };

    if !local.merge(&remote) {
        return false;
    }

    if let Err(e) = local.save_local(username.as_bytes()).await {
        warn!("Failed to save merged {}: {e}", std::any::type_name::<T>());
        return false;
    }
    true
}
