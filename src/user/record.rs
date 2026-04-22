//! Identity record DHT operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Identity records use DFLT(16) with profile/security/app-state,
//! encrypted keypair blob, feature pointers, and routing/compression metadata.

use anyhow::{Context, Result};
use dioxus::prelude::ReadableExt;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

use crate::{
    USER,
    models::app_state::AppState,
    storage::store_trait::DhtSubkey,
    user::{
        User,
        sync_models::{ChildPointer, FeatureId, SyncPointers},
    },
    veilid::{core::get_veilid_api, store},
};

#[path = "record_identity.rs"]
mod identity;

pub async fn create_directory_entry(username: &str, key: &RecordKey) -> Result<()> {
    identity::create_directory_entry(username, key).await
}

pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    identity::create_identity_record(user, app_state, password_secret).await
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
        let p = SyncPointers::read_from(dht_key.clone(), secret).await?;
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
            .write_to(dht_key, Some(keypair.clone()), secret)
            .await?;

        if is_current_user {
            crate::session::phase::mutate_authenticated_user(|user| {
                let mut current = user.runtime.sync_pointers.clone().unwrap_or(updated);
                current.set_pointer_for(fid, cp_clone);
                user.set_sync_pointers(current);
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
        store::create_record_with_keypair(DHTSchema::dflt(expected_count)?, owner.clone()).await?;

    let cp = ChildPointer {
        key: key.to_string(),
        subkey_count: expected_count,
    };

    get_veilid_api()
        .await?
        .routing_context()?
        .close_dht_record(key.clone())
        .await?;

    Ok((key, cp, true))
}

pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(
    crate::user::sync_models::SyncProfile,
    crate::user::sync_models::SyncSecurity,
    crate::user::sync_models::SyncAppState,
    crate::user::sync_models::SyncPointers,
)> {
    identity::sync_from_dht(dht_key, password_secret).await
}

pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    identity::derive_dht_secret(password_hash).await
}

pub async fn write_keypair_blob(key: &RecordKey, user: &User) -> Result<()> {
    identity::write_keypair_blob(key, user).await
}

pub async fn reencrypt_subkeys(
    dht_key: &RecordKey,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
    user: &User,
) -> Result<()> {
    identity::reencrypt_subkeys(dht_key, old_secret, new_secret, user).await
}
