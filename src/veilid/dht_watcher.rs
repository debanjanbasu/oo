//! DHT `ValueChange` watcher for real-time pull synchronization.
//!
//! Listens for Veilid DHT value changes and pulls updated data from remote devices.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::{logger::tracing::{info, warn}, prelude::ReadableExt};
use veilid_core::{KeyPair, RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    components::sync_toast::show_sync_toast,
    helpers::sync_status::refresh_sync_status,
    models::{
        chat::conversation::ConversationIndex,
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
    },
    user,
    veilid::{dht_sync, dict_sync},
    USER,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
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

            let totp_changed = if let Some(kp) = keypair.as_ref() {
                pull_totp(&username, user_key.clone(), &secret, kp).await
            } else {
                false
            };

            let chat_changed = if let Some(kp) = keypair.as_ref() {
                pull_chat(&username, user_key.clone(), &secret, kp).await
            } else {
                false
            };

            // Check and sync dictionaries from DHT if remote has a newer version
            if let Err(e) = dict_sync::check_and_sync(user_key.clone(), &secret).await {
                #[cfg(debug_assertions)]
                info!("Dictionary sync check failed: {e}");
            }

            if user_changed || totp_changed || chat_changed {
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

async fn pull_totp(
    username: &str,
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> bool {
    let Ok(totp_key) = dht_sync::resolve_totp_child_key(dht_key, secret, keypair).await else {
        return false;
    };

    let Ok(remote_tokens) = TotpTokenList::load_from_dht(totp_key, secret).await else {
        return false;
    };

    let Ok(mut local_tokens) = TotpTokenList::load(username).await else {
        return false;
    };

    if !local_tokens.merge(&remote_tokens) {
        return false;
    }

    if let Err(e) = local_tokens.save(username).await {
        #[cfg(debug_assertions)]
        info!("Failed to save merged TOTP tokens: {e}");
        return false;
    }
    true
}

async fn pull_chat(
    username: &str,
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> bool {
    let Ok(conv_key) = dht_sync::resolve_conversations_child_key(dht_key, secret, keypair).await
    else {
        return false;
    };

    let Ok(remote_index) = ConversationIndex::load_from_dht(conv_key, secret).await else {
        return false;
    };

    let Ok(mut local_index) = ConversationIndex::load(username).await else {
        return false;
    };

    if !local_index.merge(&remote_index) {
        return false;
    }

    if let Err(e) = local_index.save(username).await {
        #[cfg(debug_assertions)]
        info!("Failed to save merged conversation index: {e}");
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

    let dht_pin_hash = String::from_utf8(security.pin_hash.clone())
        .unwrap_or_else(|_| user.pin_hash().to_string());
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
