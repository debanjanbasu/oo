//! Chat helper utilities.

use std::str::FromStr;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use dioxus::{logger::tracing::warn, prelude::ReadableExt};
use veilid_core::RecordKey;

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        store_lock::lock_store,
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
    #[error("Cannot add yourself as a contact")]
    SelfContact,
    #[error("Complete onboarding first — no DHT identity yet")]
    NoIdentity,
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
            "user" => username = Some(percent_decode(value)),
            "dht" => dht = Some(percent_decode(value)),
            _ => {}
        }
    }

    Some((username?, dht?))
}

/// Minimal percent-decoding for URL query values (`%XX` → byte).
fn percent_decode(input: &str) -> String {
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let Some(hi) = hex_val(bytes[i + 1])
            && let Some(lo) = hex_val(bytes[i + 2])
        {
            out.push(hi << 4 | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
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
/// Uses store locks to prevent concurrent mutation races.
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
        let user = guard.as_ref().ok_or(ChatInputError::NotLoggedIn)?;
        (
            user.username().to_string(),
            user.keypair.clone(),
            user.dht_key_arc(),
        )
    };

    // Bug #27: prevent adding yourself as a contact
    if username == current_username {
        return Err(ChatInputError::SelfContact);
    }

    // Bug #26: fail clearly if identity doesn't exist yet
    if my_dht_key_str.is_empty() {
        return Err(ChatInputError::NoIdentity);
    }

    // Use store lock to prevent concurrent contact list mutations (bug #4)
    let _guard = lock_store(current_username.as_bytes()).await;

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

    // Create conversation records on DHT if we have a keypair
    if let Some(ref kp) = keypair
        && let Some(secret) = user::dht_secret_for_username(&current_username).await
    {
        setup_conversation_dht(
            &current_username, &my_dht_key_str, &username, &dht_key_str,
            kp, &secret, &mut contact_list,
        )
        .await;
    }

    Ok(())
}

/// Creates DHT records for a new conversation and updates local state.
///
/// Steps: create manifest → create feed → update roster → save locally →
/// add to `ConversationIndex` → upgrade contact to Active.
async fn setup_conversation_dht(
    current_username: &str,
    my_dht_key_str: &str,
    username: &str,
    dht_key_str: &str,
    kp: &veilid_core::KeyPair,
    secret: &veilid_core::SharedSecret,
    contact_list: &mut ContactList,
) {
    let manifest_key = match dht_sync::create_manifest_record(
        current_username, my_dht_key_str, username, dht_key_str, secret,
    )
    .await
    {
        Ok(key) => key,
        Err(e) => {
            warn!("Failed to create manifest record: {e}");
            return;
        }
    };
    let manifest_key_str = manifest_key.to_string();

    // Create our own participant feed and update roster
    if let Ok(feed_key) = dht_sync::create_participant_feed(kp, secret).await {
        if let Err(e) = dht_sync::update_roster_feed_key(
            manifest_key.clone(), Some(kp.clone()), secret, current_username, &feed_key.to_string(),
        )
        .await
        {
            warn!("Failed to update roster feed key: {e}");
        }

        // Save manifest + roster locally
        let manifest = crate::models::chat::manifest::ConversationManifest::new_direct(
            my_dht_key_str, username,
        );
        if let Err(e) = manifest.save_local_manifest(manifest_key_str.as_bytes()).await {
            warn!("Failed to save manifest locally: {e}");
        }
        if let Ok(roster) = dht_sync::load_roster(manifest_key.clone(), secret).await
            && let Err(e) = roster.save_local_roster(manifest_key_str.as_bytes()).await
        {
            warn!("Failed to save roster locally: {e}");
        }
    } else {
        warn!("Failed to create participant feed");
    }

    // Add to ConversationIndex
    let mut conv_index = ConversationIndex::load_local(current_username.as_bytes())
        .await
        .unwrap_or_default();
    conv_index.add_entry(ConversationEntry::new(&manifest_key_str, username, username));
    if let Err(e) = conv_index
        .save_local_then_enqueue(current_username.as_bytes(), current_username)
        .await
    {
        warn!("Failed to save conversation index: {e}");
    }

    // Upgrade contact to Active with manifest key
    if let Some(c) = contact_list.contacts.iter_mut().find(|c| c.username == username) {
        c.conversation_record_key = manifest_key_str;
        c.status = ContactStatus::Active;
        c.updated_at = now_epoch_millis();
    }
    if let Err(e) = contact_list
        .save_local_then_enqueue(current_username.as_bytes(), current_username)
        .await
    {
        warn!("Failed to save contact list: {e}");
    }

    crate::veilid::peer_signal::send_signal(
        dht_key_str,
        &crate::veilid::peer_signal::PeerSignal::ConversationInvite { manifest_key },
    )
    .await;
}
