//! Chat helper utilities.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

use crate::{
    chat::{
        contact::{ChatContact, ContactList, ContactStatus},
        conversation::{ConversationEntry, ConversationIndex},
        record,
    },
    helpers::{
        async_utils::now_epoch_millis, spawn, store_lock::lock_store,
        sync::background_errors::report_nonfatal, sync::store_trait,
    },
    models::pending_operation::OpType,
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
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

    let payload = if let Some(encoded) = trimmed.strip_prefix("oo://chat?data=") {
        let decoded = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| ChatInputError::InvalidFormat)?;
        String::from_utf8(decoded).map_err(|_| ChatInputError::InvalidFormat)?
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

    if parts.next().is_some() {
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
    if parse_record_key(&dht_key_str).is_err() {
        return Err(ChatInputError::InvalidDhtKey);
    }

    // Get current user context
    let ctx = UserCtx::try_current().ok_or(ChatInputError::NotLoggedIn)?;

    // Bug #27: prevent adding yourself as a contact
    if username == ctx.username.as_ref() {
        return Err(ChatInputError::SelfContact);
    }

    // Bug #26: fail clearly if identity doesn't exist yet
    if !ctx.has_identity() {
        return Err(ChatInputError::NoIdentity);
    }

    // Use store lock to prevent concurrent contact list mutations (bug #4)
    let _guard = lock_store(ctx.storage_key()).await;

    let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key())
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
        .persist_and_sync(&ctx)
        .await
        .map_err(ChatInputError::SaveFailed)?;

    // Create conversation records on DHT in the background so add-contact UX
    // can complete immediately after local pending-contact persistence.
    if let Some(ref kp) = ctx.keypair {
        let ctx_clone = ctx.clone();
        let username_clone = username.clone();
        let dht_key_clone = dht_key_str.clone();
        let keypair_clone = kp.clone();
        spawn(async move {
            if let Err(e) =
                setup_conversation_dht(&ctx_clone, &username_clone, &dht_key_clone, &keypair_clone)
                    .await
            {
                report_nonfatal("chat.chat_helpers", "Failed to set up conversation DHT", e);
            }
        });
    }

    Ok(())
}

/// Retries DHT conversation setup for a contact still in `Pending` state.
///
/// Spawns the DHT creation flow in the background, identical to the initial
/// add-contact path. Safe to call multiple times — if the contact is already
/// `Active` it returns immediately.
pub fn retry_pending_contact(contact: &ChatContact) {
    if contact.status != ContactStatus::Pending {
        return;
    }
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    let Some(ref kp) = ctx.keypair else { return };
    let username = contact.username.clone();
    let dht_key = contact.dht_key.clone();
    let keypair = kp.clone();
    spawn(async move {
        if let Err(e) = setup_conversation_dht(&ctx, &username, &dht_key, &keypair).await {
            report_nonfatal("chat.chat_helpers", "Retry: failed to set up conversation DHT", e);
        }
    });
}

/// Creates a SMPL conversation record on DHT and updates local state.
///
/// Steps: create SMPL record → write initial feed meta → save locally →
/// add to `ConversationIndex` → upgrade contact to Active.
async fn setup_conversation_dht(
    ctx: &UserCtx,
    username: &str,
    dht_key_str: &str,
    kp: &veilid_core::KeyPair,
) -> Result<(), anyhow::Error> {
    let (manifest_key, conv_key) = record::create_smpl_conversation(
        ctx.account_id.as_ref(),
        ctx.username.as_ref(),
        ctx.dht_key.as_ref(),
        username,
        dht_key_str,
    )
    .await?;
    let manifest_key_str = manifest_key.to_string();

    record::write_initial_feed_meta(manifest_key.clone(), kp.clone(), 0, &conv_key).await?;

    let manifest =
        crate::chat::manifest::ConversationManifest::new_direct(ctx.dht_key.as_ref(), username);
    let mut conv = crate::chat::local_store::load(&manifest_key_str)
        .await
        .unwrap_or_default();
    conv.manifest = manifest;
    conv.set_conv_key(&conv_key);
    if let Ok(roster) = record::load_roster(manifest_key.clone(), &conv_key).await {
        conv.roster = roster;
    }
    crate::chat::local_store::save(&manifest_key_str, &conv).await?;

    let mut conv_index =
        crate::helpers::sync::store_trait::load_local::<ConversationIndex>(ctx.storage_key())
            .await
            .unwrap_or_default();
    conv_index.add_entry(ConversationEntry::new(
        &manifest_key_str,
        username,
        username,
    ));
    conv_index.persist_and_sync(ctx).await?;

    for op_type in [
        OpType::ConvManifestSync,
        OpType::ConvRosterSync,
        OpType::ConvKeyRingSync,
        OpType::ConvFeedSync,
    ] {
        if let Err(e) = ctx.enqueue_for_target(op_type, &manifest_key_str).await {
            report_nonfatal(
                "chat.chat_helpers",
                "Failed to enqueue operation for new conversation",
                format!("{op_type:?}: {e}"),
            );
        }
    }

    let _guard = lock_store(ctx.storage_key()).await;
    let mut contact_list = store_trait::load_local::<ContactList>(ctx.storage_key()).await?;
    if let Some(c) = contact_list
        .contacts
        .values_mut()
        .find(|c| c.username == username)
    {
        c.conversation_record_key.clone_from(&manifest_key_str);
        c.status = ContactStatus::Active;
        c.updated_at = now_epoch_millis();
        contact_list.persist_and_sync(ctx).await?;
    }

    if let Ok(my_identity_key) = parse_record_key(ctx.dht_key.as_ref()) {
        crate::chat::signal::send_signal(
            dht_key_str,
            &crate::chat::signal::PeerSignal::ConversationInvite {
                manifest_key,
                inviter_key: my_identity_key,
            },
        )
        .await;
    }
    Ok(())
}
