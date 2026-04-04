//! Identity record DHT operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Each identity record uses DFLT(16) with subkeys:
//! 0 – Profile (username, DOB, terms)
//! 1 – Security (PIN hash, biometrics flag)
//! 2 – App state (nav order, theme preference)
//! 3 – Encrypted keypair blob (already password-encrypted, stored raw)
//! 4 – Pointers to child DHT records (TOTP, future features)
//! 5 – Dictionary metadata (`dict_version`, Automerge CRDT)
//! 6 – Trained dictionary blob (encrypt-only, no dict-compression)
//! 7 – Reserved (formerly structured dictionary)
//! 8 – Active route blob for direct peer signaling (unencrypted)
//! 9–15 – Reserved for future inline data

use std::collections::HashMap;

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        encryption::{app_pepper, crypto_system},
        store_lock::lock_store,
        sync::store_trait::{DhtSubkey, DhtSyncableChild, Mergeable},
    },
    identity::models::{ChildPointer, FeatureId, SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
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
use dioxus::prelude::ReadableExt;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

const SUBKEY_KEYPAIR: u32 = 3;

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
    let keypair = user.runtime.keypair.as_ref()
        .context("No keypair available for identity creation")?;
    let key = store::create_record_with_keypair(DHTSchema::dflt(16)?, keypair.clone()).await?;

    let profile = SyncProfile::from(user);
    let security = SyncSecurity::from(user);
    let app_state = SyncAppState {
        nav_order: app_state.nav_bar_items.iter().map(|i| i.id.as_str().to_string()).collect(),
        theme: app_state.theme.clone(),
    };

    // Pre-create child record for TOTP (index 4 registry)
    let (totp_key, _totp_cp, _totp_mig) =
        ensure_child_record(None, TotpTokenList::CHILD_SUBKEYS, keypair)
            .await?;

    let mut pointers = SyncPointers {
        pointers: HashMap::new(),
        dict_version: 1,
    };
    pointers.set_pointer_for(
        TotpTokenList::feature_id(),
        ChildPointer { key: totp_key.to_string(), subkey_count: TotpTokenList::CHILD_SUBKEYS },
    );

    let write_result = tokio::try_join!(
        write_initial(&key, SyncProfile::SUBKEY, &profile, password_secret),
        write_initial(&key, SyncSecurity::SUBKEY, &security, password_secret),
        write_initial(&key, SyncAppState::SUBKEY, &app_state, password_secret),
        write_keypair_blob(&key, user),
        write_initial(&key, SyncPointers::SUBKEY, &pointers, password_secret),
    );

    // Always close the record — even on write errors
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;
    write_result?;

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
                (user.runtime.sync_pointers.clone(), true)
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
            && user.runtime.sync_pointers.is_none()
        {
             user.set_sync_pointers(p.clone());
        }
        p
    };
    
    // Check registry first
    if let Some(cp) = pointers.pointer_for(&T::feature_id())
        && let Ok(key) = cp.record_key()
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
        let mut updated = pointers;
        let cp_clone = new_cp.clone();
        T::set_child_pointer(&mut updated, new_cp);
        
        updated.write_to(dht_key, Some(keypair.clone()), secret).await?;

        if is_current_user
            && let Some(user) = USER.write().as_mut()
        {
            let mut current = user.runtime.sync_pointers.clone().unwrap_or(updated);
            T::set_child_pointer(&mut current, cp_clone);
            user.set_sync_pointers(current);
        }
    }

    Ok(key)
}

/// Resolves the child record key by string ID and subkey count.
///
/// String-ID equivalent of [`resolve_child_key_for`] — used by the
/// `SyncModel` framework where the feature ID and subkey count are
/// `const` values instead of trait associated constants.
pub async fn resolve_child_key_for_id(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
    feature_id: &str,
    child_subkeys: u16,
) -> Result<RecordKey> {
    let fid = FeatureId::new(feature_id);

    let (cached_pointers, is_current_user) = {
        let guard = USER.read();
        guard.as_ref().map_or((None, false), |user| {
            if user.dht_key().parse::<RecordKey>().ok().as_ref() == Some(&dht_key) {
                (user.runtime.sync_pointers.clone(), true)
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
            && user.runtime.sync_pointers.is_none()
        {
            user.set_sync_pointers(p.clone());
        }
        p
    };

    if let Some(cp) = pointers.pointer_for(&fid)
        && let Ok(key) = cp.record_key()
    {
        return Ok(key);
    }

    let (key, new_cp, migrated) = ensure_child_record(
        pointers.pointer_for(&fid),
        child_subkeys,
        keypair,
    )
    .await?;

    if migrated {
        let mut updated = pointers;
        let cp_clone = new_cp.clone();
        updated.set_pointer_for(fid.clone(), new_cp);

        updated.write_to(dht_key, Some(keypair.clone()), secret).await?;

        if is_current_user
            && let Some(user) = USER.write().as_mut()
        {
            let mut current = user.runtime.sync_pointers.clone().unwrap_or(updated);
            current.set_pointer_for(fid, cp_clone);
            user.set_sync_pointers(current);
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
        let key = cp.record_key().context("invalid child record key in pointer")?;
        if cp.subkey_count == expected_count {
            return Ok((key, cp.clone(), false));
        }
        // Subkey count changed — create a fresh record with the expected schema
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
                store::load_opt(&key, SyncProfile::SUBKEY, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 0 (profile): load failed")
            },
            async {
                store::load_opt(&key, SyncSecurity::SUBKEY, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 1 (security): load failed")
            },
            async {
                store::load_opt(&key, SyncAppState::SUBKEY, password_secret, false, CompressionDomain::Structured)
                    .await.context("subkey 2 (app_state): load failed")
            },
            async {
                store::load_opt(&key, SyncPointers::SUBKEY, password_secret, false, CompressionDomain::Structured)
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
    sync_manager::with_record(dht_key.clone(), user.runtime.keypair.clone(), |key| async move {
        for subkey in [SyncProfile::SUBKEY, SyncSecurity::SUBKEY, SyncAppState::SUBKEY, SyncPointers::SUBKEY] {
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
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<bool> {
    let child_key = resolve_child_key_for::<T>(user_key.clone(), secret, keypair).await?;
    let remote = T::load_from_dht(child_key, secret).await?;
    let _guard = lock_store(account_id.as_bytes()).await;
    let mut local = T::load_local(account_id.as_bytes()).await?;

    if !local.merge(&remote) {
        return Ok(false);
    }

    local.save_local(account_id.as_bytes()).await?;
    Ok(true)
}
