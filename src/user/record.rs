//! Identity record DHT operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Identity records use DFLT(16) with profile/security/app-state,
//! encrypted keypair blob, feature pointers, and routing/compression metadata.

use std::collections::HashMap;

use anyhow::{Context, Result};
use bytes::Bytes;
use dioxus::prelude::ReadableExt;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

use crate::{
    USER,
    compression::codec::CompressionDomain,
    helpers::encryption::{app_pepper, crypto_system},
    models::{app_state::AppState, totp::TotpTokenList},
    storage::{
        automerge::{from_automerge, reconcile_to_automerge},
        store_trait::{CrdtModel, DhtSubkey},
    },
    user::{
        User,
        sync_models::{ChildPointer, FeatureId, SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
    },
    veilid::{core::ensure_local_api, store, sync_manager},
};

const SUBKEY_KEYPAIR: u32 = 3;

/// Creates a mapping from username to identity key in the global directory.
pub async fn create_directory_entry(username: &str, key: &RecordKey) -> Result<()> {
    let api = ensure_local_api().await?;
    let table = api.table_store()?.open("oo_directory", 1).await?;
    table
        .store(0, username.as_bytes(), key.to_string().as_bytes())
        .await?;
    Ok(())
}

/// Creates the initial DFLT(16) identity record for a new user.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let keypair = user
        .runtime
        .keypair
        .as_ref()
        .context("No keypair available for identity creation")?;
    let key = store::create_record_with_keypair(DHTSchema::dflt(16)?, keypair).await?;

    let profile = SyncProfile::from(user);
    let security = SyncSecurity::from(user);
    let app_state = SyncAppState {
        nav_order: app_state.nav_order.clone(),
        theme: app_state.theme.clone(),
        ..SyncAppState::default()
    };

    let (totp_key, _totp_cp, _totp_mig) =
        ensure_child_record(None, TotpTokenList::CHILD_SUBKEYS, keypair).await?;

    let mut pointers = SyncPointers {
        pointers: HashMap::new(),
        dict_version: 1,
    };
    pointers.set_pointer_for(
        TotpTokenList::feature_id(),
        ChildPointer {
            key: totp_key.to_string(),
            subkey_count: TotpTokenList::CHILD_SUBKEYS,
        },
    );

    let write_result = tokio::try_join!(
        write_initial(&key, SyncProfile::SUBKEY, &profile, password_secret),
        write_initial(&key, SyncSecurity::SUBKEY, &security, password_secret),
        write_initial(&key, SyncAppState::SUBKEY, &app_state, password_secret),
        write_keypair_blob(&key, user),
        write_initial(&key, SyncPointers::SUBKEY, &pointers, password_secret),
    );

    store::close_record(&key).await?;
    write_result?;

    Ok(key)
}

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
        let p = SyncPointers::read_from(&dht_key, secret).await?;
        if is_current_user {
            crate::session::phase::mutate_authenticated_user(|user| {
                if user.runtime.sync_pointers.is_none() {
                    user.set_sync_pointers(p.clone());
                }
            });
        }
        p
    };

    if let Some(cp) = pointers.pointer_for(&fid)
        && let Ok(key) = cp.record_key()
    {
        return Ok(key);
    }

    let (key, new_cp, migrated) =
        ensure_child_record(pointers.pointer_for(&fid), child_subkeys, keypair).await?;

    if migrated {
        let mut updated = pointers;
        let cp_clone = new_cp.clone();
        updated.set_pointer_for(fid.clone(), new_cp);

        updated
            .write_to(&dht_key, Some(keypair), secret)
            .await?;

        if is_current_user {
            crate::session::phase::mutate_authenticated_user(|user| {
                let current = user.runtime.sync_pointers.get_or_insert(updated);
                current.set_pointer_for(fid, cp_clone);
            });
        }
    }

    Ok(key)
}

pub async fn ensure_child_record(
    pointer: Option<&ChildPointer>,
    expected_count: u16,
    owner: &KeyPair,
) -> Result<(RecordKey, ChildPointer, bool)> {
    if let Some(cp) = pointer {
        let key = cp
            .record_key()
            .context("invalid child record key in pointer")?;
        if cp.subkey_count == expected_count {
            return Ok((key, cp.clone(), false));
        }
    }

    let key =
        store::create_record_with_keypair(DHTSchema::dflt(expected_count)?, owner).await?;

    let cp = ChildPointer {
        key: key.to_string(),
        subkey_count: expected_count,
    };

    store::close_record(&key).await?;

    Ok((key, cp, true))
}

/// Pulls identity from DHT and returns merged sync data including pointers.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState, SyncPointers)> {
    sync_manager::with_record(&dht_key, None::<&KeyPair>, |key| async move {
        let (profile_bytes, security_bytes, app_state_bytes, pointers_bytes) = tokio::try_join!(
            async {
                store::load_opt(
                    &key,
                    SyncProfile::SUBKEY,
                    password_secret,
                    false,
                    CompressionDomain::Structured,
                )
                .await
                .context("subkey 0 (profile): load failed")
            },
            async {
                store::load_opt(
                    &key,
                    SyncSecurity::SUBKEY,
                    password_secret,
                    false,
                    CompressionDomain::Structured,
                )
                .await
                .context("subkey 1 (security): load failed")
            },
            async {
                store::load_opt(
                    &key,
                    SyncAppState::SUBKEY,
                    password_secret,
                    false,
                    CompressionDomain::Structured,
                )
                .await
                .context("subkey 2 (app_state): load failed")
            },
            async {
                store::load_opt(
                    &key,
                    SyncPointers::SUBKEY,
                    password_secret,
                    false,
                    CompressionDomain::Structured,
                )
                .await
                .context("subkey 4 (pointers): load failed")
            },
        )?;
        let profile: SyncProfile = profile_bytes
            .as_deref()
            .map_or_else(|| Ok(SyncProfile::default()), from_automerge)?;
        let security: SyncSecurity = security_bytes
            .as_deref()
            .map_or_else(|| Ok(SyncSecurity::default()), from_automerge)?;
        let app_state: SyncAppState = app_state_bytes
            .as_deref()
            .map_or_else(|| Ok(SyncAppState::default()), from_automerge)?;
        let pointers: SyncPointers = pointers_bytes
            .as_deref()
            .map_or_else(|| Ok(SyncPointers::default()), from_automerge)?;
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
///
/// Idempotent: if a subkey was already rewritten (decryption with `old_secret`
/// fails but `new_secret` succeeds), it is skipped. This prevents livelock
/// when a partial-success retry re-encounters already-migrated subkeys.
pub async fn reencrypt_subkeys(
    dht_key: &RecordKey,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
    writer_keypair: &KeyPair,
    user: &User,
) -> Result<()> {
    sync_manager::with_record(
        dht_key,
        Some(writer_keypair),
        |key| async move {
            // Read phase: load all 4 subkeys in parallel (try old_secret first).
            let (r0, r1, r2, r3) = tokio::try_join!(
                try_load_for_reencrypt(
                    &key,
                    SyncProfile::SUBKEY,
                    old_secret,
                    new_secret
                ),
                try_load_for_reencrypt(
                    &key,
                    SyncSecurity::SUBKEY,
                    old_secret,
                    new_secret
                ),
                try_load_for_reencrypt(
                    &key,
                    SyncAppState::SUBKEY,
                    old_secret,
                    new_secret
                ),
                try_load_for_reencrypt(
                    &key,
                    SyncPointers::SUBKEY,
                    old_secret,
                    new_secret
                ),
            )?;

            // Write phase: re-encrypt subkeys that were loaded with old_secret.
            tokio::try_join!(
                async {
                    if let Some(ref data) = r0 {
                        store::store(&key, SyncProfile::SUBKEY, data, new_secret).await
                    } else {
                        Ok(())
                    }
                },
                async {
                    if let Some(ref data) = r1 {
                        store::store(&key, SyncSecurity::SUBKEY, data, new_secret).await
                    } else {
                        Ok(())
                    }
                },
                async {
                    if let Some(ref data) = r2 {
                        store::store(&key, SyncAppState::SUBKEY, data, new_secret).await
                    } else {
                        Ok(())
                    }
                },
                async {
                    if let Some(ref data) = r3 {
                        store::store(&key, SyncPointers::SUBKEY, data, new_secret).await
                    } else {
                        Ok(())
                    }
                },
            )?;

            write_keypair_blob(&key, user).await?;

            Ok(())
        },
    )
    .await
}

/// Attempt to load a subkey decrypted with `old_secret`; if that fails, check
/// whether it is already readable with `new_secret` (idempotent skip).
async fn try_load_for_reencrypt(
    key: &RecordKey,
    subkey: u32,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
) -> Result<Option<Bytes>> {
    match store::load_opt(key, subkey, old_secret, true, CompressionDomain::Structured).await {
        Ok(opt) => Ok(opt),
        Err(_) => {
            // Decryption with old_secret failed — check if already migrated.
            if store::load_opt(key, subkey, new_secret, true, CompressionDomain::Structured)
                .await
                .is_ok_and(|v| v.is_some())
            {
                Ok(None) // already re-encrypted
            } else {
                anyhow::bail!(
                    "subkey {subkey}: decryption failed with both old and new secret"
                )
            }
        }
    }
}

/// Write an automerge document to a subkey for the first time (no DHT read).
async fn write_initial<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    subkey: u32,
    data: &T,
    secret: &SharedSecret,
) -> Result<()> {
    let bytes = reconcile_to_automerge(None, data)?;
    store::store(key, subkey, &bytes, secret).await
}
