//! Chat helper utilities.

use anyhow::anyhow;

use crate::{
    chat::contact::{ChatContact, ContactList},
    config,
    helpers::{spawn, store_lock::lock_store},
    platform::share_urls::{self, ShareUrl},
    storage::store_trait,
    user::{ctx::UserCtx, validation::validate_username},
    veilid::core::parse_record_key,
};

#[path = "chat_helpers_flow.rs"]
mod flow;

pub use flow::{finalize_conversation_bootstrap, retry_pending_contact};

/// Errors from parsing contact input strings.
#[derive(Debug, thiserror::Error)]
pub enum ChatInputError {
    #[error("Invalid format. expected: username|dht_key")]
    InvalidFormat,
    #[error("Input too long")]
    InputTooLong,
    #[error("Invalid username")]
    InvalidUsername,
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

fn normalize_contact_parts<'a>(
    username: &'a str,
    dht_key: &'a str,
) -> Result<(&'a str, &'a str), ChatInputError> {
    let username = username.trim();
    let dht_key = dht_key.trim();
    if username.is_empty() || dht_key.is_empty() {
        return Err(ChatInputError::InvalidFormat);
    }
    if !validate_username(username) {
        return Err(ChatInputError::InvalidUsername);
    }
    Ok((username, dht_key))
}

pub fn parse_contact_input(input: &str) -> Result<(String, String), ChatInputError> {
    let trimmed = input.trim();

    if trimmed.len() > config::chat::MAX_CONTACT_INPUT_LEN {
        return Err(ChatInputError::InputTooLong);
    }

    if trimmed.contains('\n')
        && let Some(token) = share_urls::extract_contact_share_token(trimmed)
    {
        return parse_contact_input(token);
    }

    if let Some(ShareUrl::Contact { username, dht_key }) = share_urls::parse_share_url(trimmed) {
        let (username, dht_key) = normalize_contact_parts(username.as_ref(), dht_key.as_ref())?;
        return Ok((username.to_string(), dht_key.to_string()));
    }

    if let Some(rest) = trimmed.strip_prefix("oo:") {
        let Some((username, dht_key)) = rest.split_once('#') else {
            return Err(ChatInputError::InvalidFormat);
        };
        let (username, dht_key) = normalize_contact_parts(username, dht_key)?;
        return Ok((username.to_string(), dht_key.to_string()));
    }

    let mut parts = trimmed.split('|');
    let Some(username) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };
    let Some(dht_key) = parts.next() else {
        return Err(ChatInputError::InvalidFormat);
    };

    if parts.next().is_some() {
        return Err(ChatInputError::InvalidFormat);
    }

    let (username, dht_key) = normalize_contact_parts(username, dht_key)?;
    Ok((username.to_string(), dht_key.to_string()))
}

/// Adds a contact from structured username + DHT key input.
/// Creates a conversation DHT record, adds the contact to the local list,
/// and enqueues sync operations.
/// Uses store locks to prevent concurrent mutation races.
pub async fn add_contact(username: &str, dht_key_str: &str) -> Result<(), ChatInputError> {
    let (username, dht_key_str) = normalize_contact_parts(username, dht_key_str)?;

    if parse_record_key(dht_key_str).is_err() {
        return Err(ChatInputError::InvalidDhtKey);
    }

    let ctx = UserCtx::try_current().ok_or(ChatInputError::NotLoggedIn)?;

    if username == ctx.username.as_ref() || dht_key_str == ctx.dht_key.as_ref() {
        return Err(ChatInputError::SelfContact);
    }

    if !ctx.has_identity() {
        return Err(ChatInputError::NoIdentity);
    }

    let _guard = lock_store(ctx.storage_key()).await;

    let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key())
        .await
        .map_err(ChatInputError::SaveFailed)?;

    if contact_list
        .contacts
        .values()
        .any(|contact| &*contact.username == username)
        || contact_list.find_by_dht_key(dht_key_str).is_some()
    {
        return Err(ChatInputError::ContactExists);
    }

    let contact = ChatContact::new(username, dht_key_str, username);
    contact_list.add_contact(contact);
    contact_list
        .persist_and_sync(&ctx)
        .await
        .map_err(ChatInputError::SaveFailed)?;
    flow::clear_contact_work_cancellation(&ctx, dht_key_str);

    if ctx.keypair.is_some() {
        let ctx_clone = ctx.clone();
        let username = username.to_string();
        let dht_key_str = dht_key_str.to_string();
        spawn(async move {
            if let Err(e) =
                flow::setup_conversation_local(&ctx_clone, &username, &dht_key_str).await
            {
                crate::storage::background_errors::report_nonfatal(
                    "chat.chat_helpers",
                    "Failed to set up local conversation",
                    e,
                );
            }
        });
    }

    Ok(())
}

/// Adds a contact from a text input string.
pub async fn add_contact_from_input(input: &str) -> Result<(), ChatInputError> {
    let (username, dht_key_str) = parse_contact_input(input)?;
    add_contact(&username, &dht_key_str).await
}

/// Undoes a recently added contact by removing it from the local contact list.
pub async fn undo_add_contact(input: &str) -> anyhow::Result<()> {
    let (_, dht_key_str) = parse_contact_input(input).map_err(|e| anyhow!("parse failed: {e}"))?;
    let ctx = UserCtx::try_current().ok_or_else(|| anyhow!("not logged in"))?;

    let (manifest_key, removed_contact) = {
        let _guard = lock_store(ctx.storage_key()).await;
        let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key()).await?;
        let manifest_key = contact_list
            .find_by_dht_key(&dht_key_str)
            .and_then(|contact| {
                (!contact.conversation_record_key.is_empty())
                    .then(|| contact.conversation_record_key.clone())
            });
        let removed_contact = contact_list.remove_by_dht_key(&dht_key_str);
        if removed_contact {
            contact_list.persist_and_sync(&ctx).await?;
        }
        flow::mark_contact_work_canceled(&ctx, &dht_key_str);
        (manifest_key, removed_contact)
    };

    if removed_contact && manifest_key.is_none() {
        crate::chat::conversation::bump_conversation_list_version();
    }

    flow::cancel_contact_queue_work(&ctx, &dht_key_str, manifest_key.as_deref()).await?;
    flow::cleanup_local_conversation_state(&ctx, &dht_key_str, manifest_key.as_deref()).await?;
    Ok(())
}
