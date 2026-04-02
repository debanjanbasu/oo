//! DHT `ValueChange` watcher for real-time pull synchronization.
//!
//! Listens for Veilid DHT value changes and pulls updated data from remote devices.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::{logger::tracing::{debug, warn}, prelude::ReadableExt};
use veilid_core::{KeyPair, RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    helpers::{
        sync::store_trait::{DhtSyncable, DhtSyncableChild, Mergeable},
        sync_status::refresh_sync_status,
    },
    models::{
        chat::{
            contact::ContactList,
            conversation::{ConversationIndex, ConversationMeta},
            message::ChatMessageList,
        },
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

    debug!("DHT value changed for user, pulling changes");

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        debug!("No DHT secret available for pull");
        return;
    };

    let result = dht_sync::sync_from_dht(user_key.clone(), &secret).await;

    match result {
        Ok((profile, security, app_state, _pointers)) => {
            let user_changed = merge_and_notify(&username, profile, security, app_state).await;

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
        debug!("Merged changes from remote device");

        if let Err(e) = update_local_user(username, profile, security).await {
            warn!("Failed to update local user: {e}");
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
    user.set_pin_hash(&security.pin_hash);
    user.set_biometrics_enabled(security.biometrics_enabled);

    user::store::store_user_bytes(username, &user.to_packed_capnp()?).await?;

    USER.write().replace(user);

    Ok(())
}

/// Handle `ValueChange` for a watched conversation record.
/// Pulls `ConversationMeta` and updates the `CONVERSATION_META` signal.
async fn handle_conversation_change(conv_key_str: String) {
    let username = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };
        user.username().to_string()
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    // Parse the actual conversation record key — this IS the record that changed,
    // not the ConversationIndex parent record.
    let Ok(conv_key) = RecordKey::from_str(&conv_key_str) else {
        return;
    };

    // 1. Update typing status / read receipts (Meta)
    if let Ok(meta) = ConversationMeta::load_from_dht(conv_key.clone(), &secret).await {
        let mut map = CONVERSATION_META.write();
        map.insert(
            conv_key_str.clone(),
            (meta.is_typing(), meta.read_up_to, meta.read_at),
        );
    }

    // 2. Update Inbox Preview (ConversationIndex)
    if let Ok(remote_msgs) = ChatMessageList::load_from_dht(conv_key, &secret).await
        && let Some(last_msg) = remote_msgs.messages.last()
        && let Ok(mut conv_index) = ConversationIndex::load_local(username.as_bytes()).await
    {
        let mut changed = false;
        if let Some(entry) = conv_index
            .conversations
            .iter_mut()
            .find(|c| c.conversation_record_key == conv_key_str)
        {
            // Only update if this message is newer than what we have
            if last_msg.timestamp > entry.last_message_at {
                entry.last_message_at = last_msg.timestamp;
                let truncated: String = last_msg.content
                    .char_indices()
                    .take_while(|(i, _)| *i < 50)
                    .map(|(_, c)| c)
                    .collect();
                entry.last_message_preview = truncated;
                if last_msg.sender_username != username {
                    entry.unread_count += 1;
                }
                changed = true;
            }
        }

        if changed {
            conv_index.last_updated = crate::helpers::async_utils::now_epoch_millis();
            conv_index.conversations.sort_by_key(|c| std::cmp::Reverse(c.last_message_at));
            if let Err(e) = conv_index.save_local(username.as_bytes()).await {
                warn!("Failed to save updated conversation index from watcher: {e}");
            }
        }
    }
}
