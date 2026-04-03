//! Conversation invite/join handlers.

use anyhow::Context;
use dioxus::{logger::tracing::{debug, warn}, prelude::ReadableExt};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        encryption::unwrap_conversation_key,
        sync::{
            automerge::from_automerge,
            store_trait::DhtSyncable,
        },
    },
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{ConversationEntry, ConversationIndex},
        local_store,
        manifest::{ConversationKeyRing, SUBKEY_KEY_RING},
        record, signal,
    },
    veilid::{store, sync_manager},
    USER,
};

use veilid_core::SharedSecret;

/// Loads the key ring from DHT, unwraps the conversation key for this member,
/// and caches both locally. Returns the conversation secret on success.
async fn resolve_invite_secret(
    manifest_key: &RecordKey,
    manifest_key_str: &str,
    my_dht_key_str: &str,
    kp: &veilid_core::KeyPair,
    inviter_key: &RecordKey,
) -> Option<SharedSecret> {
    let key_ring_bytes = match sync_manager::with_record(manifest_key.clone(), None, |key| async move {
        store::load_unencrypted(&key, SUBKEY_KEY_RING, true)
            .await?
            .context("Key ring not found on manifest")
    }).await {
        Ok(bytes) => bytes,
        Err(e) => {
            warn!("Failed to load key ring for invite {manifest_key_str}: {e}");
            return None;
        }
    };
    let key_ring: ConversationKeyRing = match from_automerge(&key_ring_bytes) {
        Ok(kr) => kr,
        Err(e) => {
            warn!("Failed to parse key ring for invite {manifest_key_str}: {e}");
            return None;
        }
    };

    let entry = key_ring.find_entry(my_dht_key_str)?;
    let inviter_key_str = inviter_key.to_string();
    let secret = match unwrap_conversation_key(&entry.wrapped_key, kp, &inviter_key_str).await {
        Ok(s) => s,
        Err(e) => {
            warn!("Failed to unwrap conversation key for invite {manifest_key_str}: {e}");
            return None;
        }
    };

    {
        let mut conv = local_store::load(manifest_key_str).await.unwrap_or_default();
        conv.key_ring = key_ring;
        conv.set_conv_key(&secret);
        if let Err(e) = local_store::save(manifest_key_str, &conv).await {
            warn!("Failed to save conversation locally: {e}");
        }
    }

    Some(secret)
}

/// Saves local conversation/contact state after accepting an invite.
async fn save_invite_local_state(
    username: &str,
    manifest_key_str: &str,
    owner_username: &str,
    owner_identity_key: &str,
    title: &str,
) {
    let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

    let mut conv_index = ConversationIndex::load_local(username.as_bytes())
        .await
        .unwrap_or_default();
    conv_index.add_entry(ConversationEntry::new(manifest_key_str, owner_username, title));
    if let Err(e) = conv_index.save_local(username.as_bytes()).await {
        warn!("Failed to save conversation index: {e}");
    }

    let mut contact_list = ContactList::load_local(username.as_bytes())
        .await
        .unwrap_or_default();
    if contact_list.find_by_username(owner_username).is_none() {
        let mut contact = ChatContact::new(owner_username, owner_identity_key, owner_username);
        contact.conversation_record_key = manifest_key_str.to_string();
        contact.status = ContactStatus::Active;
        contact_list.add_contact(contact);
        if let Err(e) = contact_list.save_local(username.as_bytes()).await {
            warn!("Failed to save contact list: {e}");
        }
    }
}

pub async fn handle_conversation_invite(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) {
    let (username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else { return };
        if user.dht_key().is_empty() { return }
        (user.username().to_string(), user.keypair.clone(), user.dht_key().to_string())
    };

    let Some(kp) = keypair.as_ref() else { return };
    let Some(secret) = resolve_invite_secret(
        &manifest_key, manifest_key_str, &my_dht_key_str, kp, &inviter_key,
    ).await else { return };

    let Ok(manifest) = record::load_manifest(manifest_key.clone(), &secret).await else {
        warn!("Failed to load manifest for invite {manifest_key_str}");
        return;
    };
    let Ok(roster) = record::load_roster(manifest_key.clone(), &secret).await else {
        warn!("Failed to load roster for invite {manifest_key_str}");
        return;
    };

    // Find our member index to compute SMPL subkeys
    let Some(member_index) = roster.members.iter().position(|m| m.identity_key == my_dht_key_str) else {
        debug!("Not in roster for manifest {manifest_key_str}");
        return;
    };

    // Write initial feed meta to our SMPL subkey
    if let Err(e) = record::write_initial_feed_meta(
        manifest_key.clone(), kp.clone(), member_index, &secret,
    ).await {
        warn!("Failed to write initial feed meta: {e}");
    }

    {
        let mut conv = local_store::load(manifest_key_str).await.unwrap_or_default();
        conv.manifest = manifest.clone();
        conv.roster = roster.clone();
        if let Err(e) = local_store::save(manifest_key_str, &conv).await {
            warn!("Failed to save conversation locally: {e}");
        }
    }

    let owner_username = roster.members.iter()
        .find(|m| m.identity_key == manifest.owner_identity_key)
        .map_or_else(|| "Unknown".to_string(), |m| m.username.clone());

    save_invite_local_state(
        &username, manifest_key_str, &owner_username,
        &manifest.owner_identity_key, &manifest.title,
    ).await;

    // Notify all existing members (not just owner) about the new feed
    let my_feed_subkey = record::member_feed_subkey(member_index);
    for member in &roster.members {
        if member.identity_key == my_dht_key_str {
            continue;
        }
        signal::send_signal(
            &member.identity_key,
            &signal::PeerSignal::NewData {
                conv_key: manifest_key.clone(),
                member_subkey: my_feed_subkey,
            },
        ).await;
    }
}
