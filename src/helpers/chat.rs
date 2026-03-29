//! Chat helper utilities.

use std::str::FromStr;

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::ReadableExt};
use veilid_core::RecordKey;

use crate::{
    helpers::{async_utils::now_epoch_millis, sync::store_trait::DhtSyncable},
    models::{
        chat::{
            contact::{ChatContact, ContactList, ContactStatus},
            conversation::{ConversationEntry, ConversationIndex, ConversationType},
        },
        user,
    },
    veilid::dht_sync,
    USER,
};

/// Adds a contact from a `"username|dht_key"` input string.
/// Creates a conversation DHT record, adds the contact to the local list,
/// and enqueues sync operations.
pub async fn add_contact_from_input(input: &str) -> Result<(), String> {
    let Some((username, dht_key_str)) = input.split_once('|') else {
        return Err("Invalid format. Expected: username|dht_key".to_string());
    };
    let username = username.trim();
    let dht_key_str = dht_key_str.trim();

    if username.is_empty() || dht_key_str.is_empty() {
        return Err("Username and DHT key are required".to_string());
    }

    // Validate DHT key format early before any expensive operations
    if RecordKey::from_str(dht_key_str).is_err() {
        return Err("Invalid DHT key format".to_string());
    }

    // Get current user context
    let (current_username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let user = guard.as_ref().ok_or_else(|| "Not logged in".to_string())?;
        (
            user.username().to_string(),
            user.keypair.clone(),
            user.dht_key_arc(),
        )
    };

    let mut contact_list = ContactList::load_local(current_username.as_bytes())
        .await
        .map_err(|e| format!("Failed to load contacts: {e}"))?;

    // Check if contact already exists
    if contact_list.find_by_username(username).is_some() {
        return Err("Contact already exists".to_string());
    }

    // Save contact in Pending state first — ensures local consistency even if DHT fails
    let contact = ChatContact::new(username, dht_key_str, username);
    contact_list.add_contact(contact);
    contact_list
        .save_local_then_enqueue(current_username.as_bytes(), &current_username)
        .await
        .map_err(|e| format!("Failed to save contact: {e}"))?;

    // Create conversation record on DHT if we have a keypair
    if let Some(ref kp) = keypair
        && !my_dht_key_str.is_empty()
        && let Ok(my_dht_key) = RecordKey::from_str(&my_dht_key_str)
        && let Some(secret) = user::dht_secret_for_username(&current_username).await
    {
        match dht_sync::create_conversation_record(username, &secret).await {
        Ok(conv_key) => {
                let conversation_key = conv_key.to_string();

                // Write remote pointer (non-fatal if fails)
                if let Err(e) = dht_sync::write_remote_pointer(
                    conv_key.clone(),
                    dht_key_str.to_string(),
                    keypair.clone(),
                    &secret,
                )
                .await
                {
                    warn!("Failed to write remote pointer: {e}");
                }

                // Add conversation to our conversations child record
                if let Ok(conv_child_key) =
                    dht_sync::resolve_child_key_for::<ConversationIndex>(my_dht_key, &secret, kp).await
                {
                    let mut conv_index = ConversationIndex::load_local(current_username.as_bytes())
                        .await
                        .unwrap_or_default();

                    let entry = ConversationEntry::new(
                        &conversation_key,
                        username,
                        username,
                        ConversationType::Direct,
                    );
                    conv_index.add_entry(entry);

                    if let Err(e) = conv_index.save_local(current_username.as_bytes()).await {
                        warn!("Failed to save conversation index locally: {e}");
                    }
                    if let Err(e) = conv_index.sync_to_dht(conv_child_key, kp.clone(), &secret).await
                    {
                        warn!("Failed to sync conversation index to DHT: {e}");
                    }
                }

                // Upgrade contact from Pending → Active with conversation key
                if let Some(c) = contact_list.contacts.iter_mut().find(|c| c.username == username) {
                    c.conversation_record_key = conversation_key;
                    c.status = ContactStatus::Active;
                    c.updated_at = now_epoch_millis();
                }
                if let Err(e) = contact_list
                    .save_local_then_enqueue(current_username.as_bytes(), &current_username)
                    .await
                {
                    warn!("Failed to save contact list: {e}");
                }
            }

            Err(e) => {
                dioxus::logger::tracing::warn!("Failed to create conversation record: {e}");
            }
        }
    }

    Ok(())
}
