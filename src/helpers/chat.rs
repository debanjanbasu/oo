//! Chat helper utilities.

use std::str::FromStr;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use dioxus::{logger::tracing::warn, prelude::ReadableExt};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        sync::store_trait::DhtSyncable,
    },
    models::{
        chat::{
            contact::{ChatContact, ContactList, ContactStatus},
            conversation::{ConversationEntry, ConversationIndex},
        },
        user,
    },
    veilid::dht_sync,
    USER,
};

/// Errors from parsing contact input strings.
#[derive(Debug, thiserror::Error)]
pub enum ChatInputError {
    #[error("Invalid format. expected: username|dht_key")]
    InvalidFormat,
    #[error("Not logged in")]
    NotLoggedIn,
    #[error("Contact already exists")]
    ContactExists,
    #[error("Invalid DHT key format")]
    InvalidDhtKey,
    #[error("Save failed: {0}")]
    SaveFailed(#[from] anyhow::Error),
}

fn parse_legacy_chat_link(input: &str) -> Option<(String, String)> {
    let query = input.strip_prefix("oo://chat?")?;
    let mut username = None::<String>;
    let mut dht = None::<String>;

    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "user" => username = Some(value.to_string()),
            "dht" => dht = Some(value.to_string()),
            _ => {}
        }
    }

    Some((username?, dht?))
}

fn parse_contact_input(input: &str) -> Result<(String, String), ChatInputError> {
    let trimmed = input.trim();

    // Compact identity: oo:username#dht_key
    if let Some(rest) = trimmed.strip_prefix("oo:") {
        let Some((username, dht_key)) = rest.split_once('#') else {
            return Err(ChatInputError::InvalidFormat);
        };
        return Ok((username.trim().to_string(), dht_key.trim().to_string()));
    }

    // Landing page URL: https://oo-app.pages.dev/#c/{username}/{dht_key}
    if let Some(fragment) = trimmed.split_once('#').map(|(_, f)| f)
        && let Some(rest) = fragment.strip_prefix("c/")
    {
        let mut parts = rest.split('/');
        let Some(username) = parts.next() else {
            return Err(ChatInputError::InvalidFormat);
        };
        let Some(dht_key) = parts.next() else {
            return Err(ChatInputError::InvalidFormat);
        };
        return Ok((username.trim().to_string(), dht_key.trim().to_string()));
    }

    if trimmed.starts_with("oo://chat?")
        && !trimmed.starts_with("oo://chat?data=")
        && let Some((username, dht_key)) = parse_legacy_chat_link(trimmed)
    {
        return Ok((username, dht_key));
    }

    let payload = if let Some(encoded) = trimmed
        .strip_prefix("oo://chat?data=")
        .or_else(|| trimmed.strip_prefix("oo://chat/?data="))
    {
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| ChatInputError::InvalidFormat)?;
        String::from_utf8(decoded)
            .map_err(|_| ChatInputError::InvalidFormat)?
    } else {
        trimmed.to_string()
    };

    let mut parts = payload.split('|');
    let Some(username) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };
    let Some(dht_key) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };

    // Backward compatibility: accept an optional third field (legacy temporary expiry),
    // but do not enforce it when adding contacts.
    if parts.next().is_some() && parts.next().is_some() {
        return Err(ChatInputError::InvalidFormat);
    }

    Ok((username.trim().to_string(), dht_key.trim().to_string()))
}

/// Adds a contact from a `"username|dht_key"` input string.
/// Creates a conversation DHT record, adds the contact to the local list,
/// and enqueues sync operations.
pub async fn add_contact_from_input(input: &str) -> Result<(), ChatInputError> {
    let (username, dht_key_str) = parse_contact_input(input)?;

    if username.is_empty() || dht_key_str.is_empty() {
        return Err(ChatInputError::InvalidFormat);
    }

    // Validate DHT key format early before any expensive operations
    if RecordKey::from_str(&dht_key_str).is_err() {
        return Err(ChatInputError::InvalidDhtKey);
    }

    // Get current user context
    let (current_username, keypair, my_dht_key_str) = {
        let guard = USER.read();
        let user = guard.as_ref().ok_or_else(|| ChatInputError::NotLoggedIn)?;
        (
            user.username().to_string(),
            user.keypair.clone(),
            user.dht_key_arc(),
        )
    };

    let mut contact_list = ContactList::load_local(current_username.as_bytes())
        .await
        .map_err(ChatInputError::SaveFailed)?;

    // Check if contact already exists
    if contact_list.find_by_username(&username).is_some() {
        return Err(ChatInputError::ContactExists);
    }

    // Save contact in Pending state first — ensures local consistency even if DHT fails
    let contact = ChatContact::new(&username, &dht_key_str, &username);
    contact_list.add_contact(contact);
    contact_list
        .save_local_then_enqueue(current_username.as_bytes(), &current_username)
        .await
        .map_err(ChatInputError::SaveFailed)?;

    // Create conversation record on DHT if we have a keypair
    if keypair.is_some()
        && !my_dht_key_str.is_empty()
        && let Some(secret) = user::dht_secret_for_username(&current_username).await
    {
        match dht_sync::create_conversation_record(&username, &secret).await {
        Ok(conv_key) => {
                let conversation_key = conv_key.to_string();

                // Write remote pointer (non-fatal if fails)
                if let Err(e) = dht_sync::write_remote_pointer(
                    conv_key.clone(),
                    dht_key_str.clone(),
                    keypair.clone(),
                    &secret,
                )
                .await
                {
                    warn!("Failed to write remote pointer: {e}");
                }

                // Add conversation to our conversations child record
                let mut conv_index = ConversationIndex::load_local(current_username.as_bytes())
                    .await
                    .unwrap_or_default();

                let entry = ConversationEntry::new(
                    &conversation_key,
                    &username,
                    &username,
                );
                conv_index.add_entry(entry);

                if let Err(e) = conv_index
                    .save_local_then_enqueue(current_username.as_bytes(), &current_username)
                    .await
                {
                    warn!("Failed to save conversation index: {e}");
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
                warn!("Failed to create conversation record: {e}");
            }
        }
    }

    Ok(())
}
