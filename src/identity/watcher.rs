//! Identity-related DHT change handling.
//!
//! Dispatches incoming `ValueChange` events: chat watchers for manifest/feed
//! records, identity pull for the user's own DHT record.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::{
    logger::tracing::warn,
    prelude::ReadableExt,
};
use veilid_core::{RecordKey, VeilidValueChange};

use crate::{
    chat::{
        contact::ContactList,
        conversation::ConversationIndex,
        manager::is_watched_conversation,
        watcher as chat_watcher,
    },
    helpers::{
        session,
        sync_status::refresh_sync_status,
    },
    identity::{models::{SyncAppState, SyncProfile, SyncSecurity}, record as identity_record},
    models::totp::TotpTokenList,
    user,
    veilid::dict_sync,
    USER,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
    let epoch = session::current_epoch();
    let change_key_str = change.key.to_string();

    if is_watched_conversation(&change_key_str) {
        chat_watcher::handle_conversation_change(change_key_str, change.subkeys, epoch).await;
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

        (user.username_arc(), user_key, user.runtime.keypair.clone())
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    let result = identity_record::sync_from_dht(user_key.clone(), &secret).await;

    // Discard if session changed during async pull
    if !session::is_current(epoch) {
        return;
    }

    match result {
        Ok((profile, security, app_state, pointers)) => {
            // Cache remote pointers so child record resolution uses fresh data
            USER.with_mut(|opt| {
                if let Some(user) = opt.as_mut() {
                    user.set_sync_pointers(pointers);
                }
            });

            let user_changed = merge_and_notify(&username, profile, security, app_state, epoch).await;

            let Some(kp) = keypair.as_ref() else {
                if user_changed {
                    refresh_sync_status().await;
                }
                return;
            };

            let (totp_changed, chat_changed, contacts_changed) = tokio::join!(
                identity_record::pull_and_merge_child::<TotpTokenList>(&username, &user_key, &secret, kp),
                identity_record::pull_and_merge_child::<ConversationIndex>(&username, &user_key, &secret, kp),
                identity_record::pull_and_merge_child::<ContactList>(&username, &user_key, &secret, kp),
            );
            let totp_changed = totp_changed.unwrap_or(false);
            let chat_changed = chat_changed.unwrap_or(false);
            let contacts_changed = contacts_changed.unwrap_or(false);

            // Check and sync dictionaries from DHT if remote has a newer version
            if let Err(e) = dict_sync::check_and_sync(user_key, &secret).await {
                warn!("Dict sync check failed: {e}");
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
