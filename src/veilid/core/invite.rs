//! Conversation invite/join handlers and local route publishing.

use std::str::FromStr;
use dioxus::{logger::tracing::{debug, warn}, prelude::ReadableExt};
use veilid_core::RecordKey;

use crate::{
    helpers::sync::store_trait::DhtSyncable,
    models::chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{ConversationEntry, ConversationIndex},
    },
    veilid::{dht_sync, peer_signal},
    USER,
};

use super::watches::watch_conversation;

pub(crate) async fn handle_conversation_invite(manifest_key: RecordKey, manifest_key_str: &str) {
    let (username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else { return };
        if user.dht_key().is_empty() { return }
        (user.username().to_string(), user.keypair.clone(), user.dht_key().to_string())
    };

    let Some(kp) = keypair.as_ref() else { return };
    let Some(secret) = crate::models::user::dht_secret_for_username(&username).await else { return };

    let Ok(manifest) = dht_sync::load_manifest(manifest_key.clone(), &secret).await else {
        warn!("Failed to load manifest for invite {manifest_key_str}");
        return;
    };
    let Ok(roster) = dht_sync::load_roster(manifest_key.clone(), &secret).await else {
        warn!("Failed to load roster for invite {manifest_key_str}");
        return;
    };

    let Some(my_entry) = roster.members.iter().find(|m| m.identity_key == my_dht_key_str) else {
        debug!("Not in roster for manifest {manifest_key_str}");
        return;
    };
    if !my_entry.feed_key.is_empty() {
        return;
    }

    let Ok(feed_key) = dht_sync::create_participant_feed(kp, &secret).await else {
        warn!("Failed to create participant feed for invite {manifest_key_str}");
        return;
    };
    let feed_key_str = feed_key.to_string();

    if let Err(e) = dht_sync::update_roster_feed_key(
        manifest_key.clone(), Some(kp.clone()), &secret, &username, &feed_key_str,
    ).await {
        warn!("Failed to update roster feed key: {e}");
    }

    if let Err(e) = manifest.save_local_manifest(manifest_key_str.as_bytes()).await {
        warn!("Failed to save manifest locally: {e}");
    }
    if let Ok(updated_roster) = dht_sync::load_roster(manifest_key.clone(), &secret).await
        && let Err(e) = updated_roster.save_local_roster(manifest_key_str.as_bytes()).await
    {
        warn!("Failed to save roster locally: {e}");
    }

    let owner_username = roster.members.iter()
        .find(|m| m.identity_key == manifest.owner_identity_key)
        .map_or_else(|| "Unknown".to_string(), |m| m.username.clone());

    {
        let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

        let mut conv_index = ConversationIndex::load_local(username.as_bytes())
            .await
            .unwrap_or_default();
        conv_index.add_entry(ConversationEntry::new(
            manifest_key_str, &owner_username, &manifest.title,
        ));
        if let Err(e) = conv_index.save_local(username.as_bytes()).await {
            warn!("Failed to save conversation index: {e}");
        }

        let mut contact_list = ContactList::load_local(username.as_bytes())
            .await
            .unwrap_or_default();
        if contact_list.find_by_username(&owner_username).is_none() {
            let mut contact = ChatContact::new(
                &owner_username, &manifest.owner_identity_key, &owner_username,
            );
            contact.conversation_record_key = manifest_key_str.to_string();
            contact.status = ContactStatus::Active;
            contact_list.add_contact(contact);
            if let Err(e) = contact_list.save_local(username.as_bytes()).await {
                warn!("Failed to save contact list: {e}");
            }
        }
    }

    peer_signal::send_signal(
        &manifest.owner_identity_key,
        &peer_signal::PeerSignal::ConversationJoin {
            manifest_key,
            feed_key,
        },
    ).await;
}

pub(crate) async fn handle_conversation_join(manifest_key: RecordKey, manifest_key_str: &str) {
    let username = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else { return };
        user.username().to_string()
    };

    let Some(secret) = crate::models::user::dht_secret_for_username(&username).await else { return };

    if let Ok(roster) = dht_sync::load_roster(manifest_key.clone(), &secret).await
        && let Err(e) = roster.save_local_roster(manifest_key_str.as_bytes()).await
    {
        warn!("Failed to save updated roster locally: {e}");
    }

    watch_conversation(manifest_key_str).await;
}

/// Creates a private route and publishes it to the user's identity DHT record.
pub(crate) async fn publish_local_route() {
    let blob = match peer_signal::create_local_route().await {
        Ok(b) => b,
        Err(e) => {
            debug!("Failed to create private route: {e}");
            return;
        }
    };

    let (dht_key, keypair) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        let Ok(key) = RecordKey::from_str(user.dht_key()) else {
            return;
        };
        (key, user.keypair.clone())
    };

    if let Err(e) = peer_signal::publish_route_to_dht(dht_key, keypair, &blob).await {
        warn!("Failed to publish route to DHT: {e}");
    }
}
