//! Conversation invite/join handlers.

use anyhow::{Context, Result};
use dioxus::prelude::ReadableExt;
use veilid_core::{RecordKey, SharedSecret};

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

/// Loads the key ring from DHT, unwraps the conversation key for this member,
/// and caches both locally. Returns the conversation secret on success.
async fn resolve_invite_secret(
    manifest_key: &RecordKey,
    my_dht_key_str: &str,
    kp: &veilid_core::KeyPair,
    inviter_key: &RecordKey,
) -> Result<SharedSecret> {
    let key_ring_bytes = sync_manager::with_record(manifest_key.clone(), None, |key| async move {
        store::load_unencrypted(&key, SUBKEY_KEY_RING, true)
            .await?
            .context("Key ring not found on manifest")
    }).await?;
    let key_ring: ConversationKeyRing = from_automerge(&key_ring_bytes)?;
    let entry = key_ring.find_entry(my_dht_key_str).context("No key ring entry for this member")?;
    let inviter_key_str = inviter_key.to_string();
    let secret = unwrap_conversation_key(&entry.wrapped_key, kp, &inviter_key_str).await?;

    let manifest_key_str = manifest_key.to_string();
    let mut conv = local_store::load(&manifest_key_str).await.unwrap_or_default();
    conv.key_ring = key_ring;
    conv.set_conv_key(&secret);
    local_store::save(&manifest_key_str, &conv).await?;

    Ok(secret)
}

/// Saves local conversation/contact state after accepting an invite.
async fn save_invite_local_state(
    username: &str,
    manifest_key_str: &str,
    owner_username: &str,
    owner_identity_key: &str,
    title: &str,
) -> Result<()> {
    let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

    let mut conv_index = ConversationIndex::load_local(username.as_bytes())
        .await
        .unwrap_or_default();
    conv_index.add_entry(ConversationEntry::new(manifest_key_str, owner_username, title));
    conv_index.save_local(username.as_bytes()).await?;

    let mut contact_list = ContactList::load_local(username.as_bytes())
        .await
        .unwrap_or_default();
    if contact_list.find_by_username(owner_username).is_none() {
        let mut contact = ChatContact::new(owner_username, owner_identity_key, owner_username);
        contact.conversation_record_key = manifest_key_str.to_string();
        contact.status = ContactStatus::Active;
        contact_list.add_contact(contact);
        contact_list.save_local(username.as_bytes()).await?;
    }
    Ok(())
}

pub async fn handle_conversation_invite(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    inviter_key: RecordKey,
) -> Result<()> {
    let (username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else { return Ok(()) };
        if user.dht_key().is_empty() { return Ok(()) }
        (user.username().to_string(), user.runtime.keypair.clone(), user.dht_key().to_string())
    };

    let Some(kp) = keypair.as_ref() else { return Ok(()) };
    let secret = resolve_invite_secret(
        &manifest_key, &my_dht_key_str, kp, &inviter_key,
    ).await?;

    let manifest = record::load_manifest(manifest_key.clone(), &secret).await?;
    let roster = record::load_roster(manifest_key.clone(), &secret).await?;

    let Some(member_index) = roster.members.iter().position(|m| m.identity_key == my_dht_key_str) else {
        return Ok(());
    };

    record::write_initial_feed_meta(
        manifest_key.clone(), kp.clone(), member_index, &secret,
    ).await?;

    {
        let mut conv = local_store::load(manifest_key_str).await.unwrap_or_default();
        conv.manifest = manifest.clone();
        conv.roster = roster.clone();
        local_store::save(manifest_key_str, &conv).await?;
    }

    let owner_username = roster.members.iter()
        .find(|m| m.identity_key == manifest.owner_identity_key)
        .map_or_else(|| "Unknown".to_string(), |m| m.username.clone());

    save_invite_local_state(
        &username, manifest_key_str, &owner_username,
        &manifest.owner_identity_key, &manifest.title,
    ).await?;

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
    Ok(())
}
