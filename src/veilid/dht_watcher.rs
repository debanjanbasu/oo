//! DHT `ValueChange` watcher for real-time pull synchronization.
//!
//! Listens for Veilid DHT value changes and pulls updated data from remote devices.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::{logger::tracing::{info, warn}, prelude::ReadableExt};
use veilid_core::{KeyPair, RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    components::sync_toast::show_sync_toast,
    helpers::{
        sync::store_trait::{DhtSyncable, DhtSyncableChild, Mergeable},
        sync_status::refresh_sync_status,
    },
    models::{
        chat::{contact::ContactList, conversation::{ConversationIndex, ConversationMeta}},
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
    },
    user,
    veilid::{dht_sync, dict_sync, veilid_core::is_watched_conversation},
    CONVERSATION_META, USER,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
    // Check if this is a watched conversation record
    let change_key_str = change.key.to_string();
    if is_watched_conversation(&change_key_str) {
        handle_conversation_change(change_key_str).await;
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

        (user.username().to_string(), user_key, user.keypair.clone())
    };

    #[cfg(debug_assertions)]
    info!("DHT value changed for user, pulling changes");

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        #[cfg(debug_assertions)]
        info!("No DHT secret available for pull");
        return;
    };

    let result = dht_sync::sync_from_dht(user_key.clone(), &secret).await;

    match result {
        Ok((profile, security, app_state, _pointers)) => {
            let user_changed = merge_and_notify(&username, profile, security, app_state).await;

            let Some(kp) = keypair.as_ref() else {
                if user_changed {
                    refresh_sync_status().await;
                    show_sync_toast("Updated from another device");
                }
                return;
            };

            let totp_changed = pull_child_if_resolved::<TotpTokenList>(
                &username, &user_key, &secret, kp,
            ).await;

            let chat_changed = pull_child_if_resolved::<ConversationIndex>(
                &username, &user_key, &secret, kp,
            ).await;

            let contacts_changed = pull_child_if_resolved::<ContactList>(
                &username, &user_key, &secret, kp,
            ).await;

            // Check and sync dictionaries from DHT if remote has a newer version
            if let Err(e) = dict_sync::check_and_sync(user_key.clone(), &secret).await {
                #[cfg(debug_assertions)]
                info!("Dictionary sync check failed: {e}");
            }

            if user_changed || totp_changed || chat_changed || contacts_changed {
                refresh_sync_status().await;
                show_sync_toast("Updated from another device");
            }
        }
        Err(e) => {
            #[cfg(debug_assertions)]
            info!("Failed to pull from DHT: {e}");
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
    let Some(child_key) = dht_sync::resolve_child_key_for::<T>(
        user_key.clone(), secret, keypair,
    ).await.ok() else {
        return false;
    };
    pull_child::<T>(username, child_key, secret).await
}

/// Generic pull-and-merge for any `DhtSyncable + Mergeable` child record.
async fn pull_child<T: DhtSyncable + Mergeable>(
    username: &str,
    child_key: RecordKey,
    secret: &SharedSecret,
) -> bool {
    let Ok(remote) = T::load_from_dht(child_key, secret).await else {
        return false;
    };

    let Ok(mut local) = T::load_local(username.as_bytes()).await else {
        return false;
    };

    if !local.merge(&remote) {
        return false;
    }

    if let Err(e) = local.save_local(username.as_bytes()).await {
        #[cfg(debug_assertions)]
        info!("Failed to save merged {}: {e}", std::any::type_name::<T>());
        return false;
    }
    true
}

async fn merge_and_notify(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    _app_state: SyncAppState,
) -> bool {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return false;
    };

    let dht_pin_hash = String::from_utf8_lossy(&security.pin_hash);
    let changed = user.dob_yyyymmdd() != profile.dob
        || user.terms_accepted() != profile.terms_accepted
        || user.pin_hash() != dht_pin_hash
        || user.biometrics_enabled() != security.biometrics_enabled;

    drop(user_guard);

    if changed {
        #[cfg(debug_assertions)]
        info!("Merged changes from remote device");

        if let Err(e) = update_local_user(username, profile, security).await {
            #[cfg(debug_assertions)]
            info!("Failed to update local user: {e}");
        }
    }

    changed
}

async fn update_local_user(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
) -> anyhow::Result<()> {
    let mut user = user::load_user(username)
        .await?
        .ok_or_else(|| anyhow!("User not found"))?;

    user.set_dob(profile.dob);
    user.set_terms_accepted(profile.terms_accepted);
    
    // Handle corrupted PIN hash from DHT gracefully - keep existing if DHT hash is invalid
    match String::from_utf8(security.pin_hash) {
        Ok(pin_hash) => user.set_pin_hash(&pin_hash),
        Err(_) => {
            #[cfg(debug_assertions)]
            warn!("Corrupted PIN hash in DHT, keeping local version");
        }
    }
    
    user.set_biometrics_enabled(security.biometrics_enabled);

    user::store::store_user_bytes(username, &user.to_packed_capnp()?).await?;

    USER.write().replace(user);

    Ok(())
}

/// Handle `ValueChange` for a watched conversation record.
/// Pulls `ConversationMeta` and updates the `CONVERSATION_META` signal.
async fn handle_conversation_change(conv_key_str: String) {
    let (username, keypair, dht_key_str) = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        let Some(kp) = user.keypair.clone() else {
            return;
        };
        (user.username().to_string(), kp, user.dht_key().to_string())
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    let Ok(dht_key) = RecordKey::from_str(&dht_key_str) else {
        return;
    };

    let Ok(resolved) = dht_sync::resolve_child_key_for::<ConversationIndex>(
        dht_key, &secret, &keypair,
    ).await else {
        return;
    };

    let resolved_str = resolved.to_string();
    if resolved_str != conv_key_str {
        return;
    }

    if let Ok(meta) = ConversationMeta::load_from_dht(resolved, &secret).await {
        let mut map = CONVERSATION_META.write();
        map.insert(conv_key_str, (meta.is_typing(), meta.read_up_to));
    }
}
