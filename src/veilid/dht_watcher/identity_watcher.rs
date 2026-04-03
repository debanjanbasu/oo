//! Identity-related DHT change handling.
//!
//! Dispatches incoming `ValueChange` events: chat watchers for manifest/feed
//! records, identity pull for the user's own DHT record.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::{
    logger::tracing::{debug, warn},
    prelude::ReadableExt,
};
use veilid_core::{KeyPair, RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    helpers::{
        session,
        store_lock::lock_store,
        sync::store_trait::{DhtSyncable, DhtSyncableChild, Mergeable},
        sync_status::refresh_sync_status,
    },
    models::{
        chat::{contact::ContactList, conversation::ConversationIndex},
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
    },
    user,
    veilid::{dht_sync, dict_sync, core::is_watched_conversation},
    USER,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
    let epoch = session::current_epoch();
    let change_key_str = change.key.to_string();

    if is_watched_conversation(&change_key_str) {
        super::chat_watcher::handle_manifest_change(change_key_str, change.subkeys, epoch).await;
        return;
    }

    // Check if this is an actively watched feed record
    let feed_manifest = crate::ACTIVE_FEED_WATCHES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&change_key_str)
        .cloned();
    if let Some(manifest_key_str) = feed_manifest {
        super::chat_watcher::handle_feed_change(change_key_str, manifest_key_str, change.subkeys, epoch).await;
        return;
    }

    let (username, user_key, keypair) = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };

        if user.dht_key().is_empty() {
            return;
        }

        let Ok(user_key) = RecordKey::from_str(user.dht_key()) else {
            return;
        };

        if change.key != user_key {
            return;
        }

        (user.username_arc(), user_key, user.keypair.clone())
    };

    debug!("DHT value changed for user, pulling changes");

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        debug!("No DHT secret available for pull");
        return;
    };

    let result = dht_sync::sync_from_dht(user_key.clone(), &secret).await;

    // Discard if session changed during async pull
    if !session::is_current(epoch) {
        return;
    }

    match result {
        Ok((profile, security, app_state, _pointers)) => {
            let user_changed = merge_and_notify(&username, profile, security, app_state, epoch).await;

            let Some(kp) = keypair.as_ref() else {
                if user_changed {
                    refresh_sync_status().await;
                }
                return;
            };

            let (totp_changed, chat_changed, contacts_changed) = tokio::join!(
                pull_child_if_resolved::<TotpTokenList>(&username, &user_key, &secret, kp),
                pull_child_if_resolved::<ConversationIndex>(&username, &user_key, &secret, kp),
                pull_child_if_resolved::<ContactList>(&username, &user_key, &secret, kp),
            );

            // Check and sync dictionaries from DHT if remote has a newer version
            if let Err(e) = dict_sync::check_and_sync(user_key, &secret).await {
                debug!("Dictionary sync check failed: {e}");
            }

            if user_changed || totp_changed || chat_changed || contacts_changed {
                refresh_sync_status().await;
            }
        }
        Err(e) => {
            warn!("Failed to pull from DHT: {e}");
        }
    }
}

/// Resolve child key for a `DhtSyncableChild` type, then pull-and-merge if successful.
async fn pull_child_if_resolved<T: DhtSyncableChild + Mergeable>(
    username: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> bool {
    let child_key = match dht_sync::resolve_child_key_for::<T>(
        user_key.clone(),
        secret,
        keypair,
    )
    .await
    {
        Ok(key) => key,
        Err(e) => {
            warn!(
                "Failed to resolve child key for {}: {e}",
                std::any::type_name::<T>()
            );
            return false;
        }
    };
    pull_child::<T>(username, child_key, secret).await
}

/// Generic pull-and-merge for any `DhtSyncable + Mergeable` child record.
/// Uses per-key store lock to serialize with concurrent local mutations.
async fn pull_child<T: DhtSyncable + Mergeable>(
    username: &str,
    child_key: RecordKey,
    secret: &SharedSecret,
) -> bool {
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

async fn merge_and_notify(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    _app_state: SyncAppState,
    epoch: u64,
) -> bool {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return false;
    };

    let dht_pin_hash = &security.pin_hash;
    let changed = user.dob_yyyymmdd() != profile.dob
        || user.terms_accepted() != profile.terms_accepted
        || user.pin_hash() != *dht_pin_hash
        || user.biometrics_enabled() != security.biometrics_enabled;

    drop(user_guard);

    if changed {
        // Discard if session changed during async work
        if !session::is_current(epoch) {
            return false;
        }
        debug!("Merged changes from remote device");

        if let Err(e) = update_local_user(username, profile, security, epoch).await {
            warn!("Failed to update local user: {e}");
        }
    }

    changed
}

async fn update_local_user(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    epoch: u64,
) -> anyhow::Result<()> {
    let mut user = user::load_user(username)
        .await?
        .ok_or_else(|| anyhow!("User not found"))?;

    user.set_dob(profile.dob);
    user.set_terms_accepted(profile.terms_accepted);
    user.set_pin_hash(&security.pin_hash);
    user.set_biometrics_enabled(security.biometrics_enabled);

    user::store::store_user_bytes(username, &user.to_packed_capnp()?).await?;

    // Only update in-memory signal if session hasn't changed
    if session::is_current(epoch) {
        USER.write().replace(user);
    }

    Ok(())
}
