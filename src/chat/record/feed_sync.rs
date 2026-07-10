//! Feed sync, archive rotation, and owner-subkey sync for conversation records.

use anyhow::{Context, Result};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::{MessagePage, ParticipantFeedMeta, message_seq_bounds},
        manifest::{ConvSubkey, ConversationKeyRing, ConversationRoster},
    },
    compression::codec::CompressionDomain,
    models::pending_operation::PendingOperation,
    storage::automerge::{from_automerge, reconcile_to_automerge},
    user::identity_context::IdentityContext,
    veilid::{store, sync_manager},
};

use super::super::storage::LocalConversation;
use super::sync_ctx::{conv_target_and_local, with_conv_sync_ctx};
use super::{member_feed_subkey, member_page_subkey};

#[path = "feed_sync_archive.rs"]
mod archive;

use archive::{split_for_rotation, write_archive_page};
pub use archive::create_archive_record_for_rotation;

/// Sync feed meta + head page to the conversation SMPL record.
///
/// When the head page exceeds `PAGE_SIZE_THRESHOLD`, performs archive rotation:
/// freezes the current head into an archive DFLT record, updates feed meta
/// with the archive key, and writes a fresh head page to the SMPL subkey.
pub async fn sync_conv_feed(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let my_identity_key = ctx.user.dht_key();
    let my_username = ctx.user.username();
    let target_key_str = op
        .target_key
        .as_deref()
        .context("ConvFeedSync op missing target_key")?
        .to_owned();
    let account_id = ctx.user.account_id().to_owned();

    with_conv_sync_ctx(
        op,
        "ConvFeedSync op missing target_key",
        ctx,
        move |c, keypair| async move {
            let member_index = c
                .conv
                .roster
                .members
                .iter()
                .position(|m| m.identity_key == my_identity_key)
                .context("Not in roster")?;
            let feed_subkey = member_feed_subkey(member_index);
            let record_key = c.record_key;
            let secret = c.secret;
            let conv = c.conv;

            let full_page = build_head_page(&conv, my_username);
            let (page, feed_meta) = resolve_head_and_meta(
                full_page,
                conv,
                &account_id,
                &target_key_str,
                &secret,
                &keypair,
            )
            .await?;

            // Write feed meta + head page to SMPL record (independent subkeys, parallel).
            let dht_write_ok = sync_manager::with_record(&record_key, Some(&keypair), |key| {
                let secret = secret.clone();
                let feed_meta = feed_meta.clone();
                async move {
                    tokio::try_join!(
                        store::reconcile_write_open(&key, feed_subkey, &secret, false, &feed_meta),
                        store::reconcile_write_open(
                            &key,
                            member_page_subkey(member_index),
                            &secret,
                            false,
                            &page,
                        ),
                    )?;
                    Ok(())
                }
            })
            .await
            .is_ok();
            if dht_write_ok {
                super::pending_archives::clear_pending_archive_if_complete(&account_id, &target_key_str).await;
            }
            Ok(())
        },
    )
    .await
}

/// Builds the head page from the current user's messages at or after
/// `head_page_start_seq`, so messages already frozen into an archive are not
/// re-archived on the next sync.
fn build_head_page(conv: &LocalConversation, my_username: &str) -> MessagePage {
    let head_start = conv.my_feed_meta.head_page_start_seq;
    let my_msgs: Vec<_> = conv
        .messages
        .iter()
        .filter(|m| *m.sender_username == *my_username && m.seq >= head_start)
        .cloned()
        .collect();
    let (_, page_seq_end) = message_seq_bounds(&my_msgs);
    MessagePage {
        messages: my_msgs,
        page_seq_start: head_start,
        page_seq_end,
    }
}

/// Resolves the head page and feed meta to write. When the head page overflows,
/// performs archive rotation: freezes the overflow into an archive DFLT record,
/// updates feed meta with the archive key, and persists the updated feed meta
/// locally so a retried op still sees the archive key.
async fn resolve_head_and_meta(
    full_page: MessagePage,
    mut conv: LocalConversation,
    account_id: &str,
    target_key_str: &str,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<(MessagePage, ParticipantFeedMeta)> {
    let Some(rotation) = split_for_rotation(&full_page) else {
        return Ok((full_page, conv.my_feed_meta.clone()));
    };

    let mut meta = conv.my_feed_meta.clone();
    let (maybe_archive_key, _is_new) =
        super::pending_archives::get_or_create_archive_key(account_id, target_key_str).await?;
    let archive_key = maybe_archive_key.context("No archive key available for rotation")?;
    meta.archive_key = archive_key;
    meta.head_page_start_seq = rotation.new_head.page_seq_start;

    write_archive_page(&rotation.archive_page, &mut meta, secret, keypair).await?;

    // Persist updated feed meta locally so subsequent syncs see the archive_key
    // even if this op is retried.
    conv.my_feed_meta = meta.clone();
    crate::nonfatal!(
        "chat.record",
        "Failed to persist feed meta after rotation",
        super::super::storage::save_for_account(account_id, target_key_str, conv).await
    );

    Ok((rotation.new_head, meta))
}

/// Generic sync for encrypted owner subkeys that implement `ConvSubkey`.
async fn sync_conv_owner_subkey<T: ConvSubkey>(
    op: &PendingOperation,
    ctx: &IdentityContext,
    label: &'static str,
    extract: fn(&super::super::storage::LocalConversation) -> &T,
) -> Result<()> {
    with_conv_sync_ctx(op, label, ctx, |c, keypair| async move {
        sync_manager::with_record(&c.record_key, Some(&keypair), |key| async move {
            store::reconcile_write_open(&key, T::SUBKEY, &c.secret, false, extract(&c.conv))
                .await?;
            Ok(())
        })
        .await
    })
    .await
}

/// Sync manifest to the conversation DHT record.
pub async fn sync_conv_manifest(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    sync_conv_owner_subkey(op, ctx, "ConvManifestSync op missing target_key", |c| {
        &c.manifest
    })
    .await
}

/// Sync roster to the conversation DHT record.
pub async fn sync_conv_roster(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    sync_conv_owner_subkey(op, ctx, "ConvRosterSync op missing target_key", |c| {
        &c.roster
    })
    .await
}

/// Sync key ring to the conversation DHT record (subkey 2, unencrypted).
pub async fn sync_conv_key_ring(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let (record_key, conv) =
        conv_target_and_local(op, "ConvKeyRingSync op missing target_key", ctx).await?;

    sync_manager::with_record(&record_key, Some(&ctx.keypair), |key| {
        let key_ring = conv.key_ring;
        async move {
            let existing = store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, false)
                .await?
                .unwrap_or_default();
            let existing_ref = if existing.is_empty() {
                None
            } else {
                Some(existing.as_ref())
            };
            let key_ring_bytes = reconcile_to_automerge(existing_ref, &key_ring)?;
            store::store_unencrypted(&key, ConversationKeyRing::SUBKEY, key_ring_bytes).await
        }
    })
    .await
}

/// Loads the roster from a conversation DHT record.
pub async fn load_roster(
    manifest_key: RecordKey,
    secret: &SharedSecret,
) -> Result<ConversationRoster> {
    let bytes = sync_manager::read_subkey(
        &manifest_key,
        ConversationRoster::SUBKEY,
        secret,
        CompressionDomain::Structured,
    )
    .await?;
    Ok(from_automerge(&bytes)?)
}
