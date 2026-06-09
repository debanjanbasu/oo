use std::{collections::HashSet, mem, sync::Arc};

use anyhow::{Context, Result, bail};
use bytes::Bytes;
use dioxus::logger::tracing::warn;
use tokio::sync::Semaphore;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    chat::{
        feed::{
            FeedMessage, MessagePage, ParticipantFeedMeta, message_dedup_key, message_sort_key,
            sort_messages,
        },
        local_store::{self, LocalConversation},
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster},
    },
    compression::codec::CompressionDomain,
    helpers::{
        bounded_concurrency::map_bounded_with_semaphore, encryption::unwrap_conversation_key,
    },
    session::epoch as session,
    storage::{automerge::from_automerge, background_errors::report_nonfatal},
    veilid::{store, sync_manager},
};

use super::super::{member_feed_subkey, member_page_subkey};

type HydrationBudget = Arc<Semaphore>;

/// Collects messages from raw page bytes without sorting; callers sort once at the end.
pub fn collect_messages(pages: Vec<Option<Bytes>>) -> Vec<FeedMessage> {
    let mut messages = Vec::new();
    for raw in pages.into_iter().flatten() {
        match from_automerge::<MessagePage>(&raw) {
            Ok(page) => messages.extend(page.messages),
            Err(e) => report_nonfatal("chat.hydration", "Failed to decode message page (corrupt data)", e),
        }
    }
    messages
}

pub fn merge_messages(
    mut existing: Vec<FeedMessage>,
    incoming: Vec<FeedMessage>,
) -> Vec<FeedMessage> {
    if incoming.is_empty() {
        return existing;
    }

    existing.reserve(incoming.len());
    let mut seen = HashSet::with_capacity(existing.len().saturating_add(incoming.len()));
    for message in &existing {
        seen.insert(message_dedup_key(message, None));
    }

    let mut needs_sort = false;
    let mut last_sort_key = existing.last().map(message_sort_key);
    for message in incoming {
        if seen.contains(&message_dedup_key(&message, None)) {
            continue;
        }
        let sort_key = message_sort_key(&message);
        if last_sort_key.is_some_and(|last| sort_key < last) {
            needs_sort = true;
        }
        existing.push(message);
        if let Some(inserted) = existing.last() {
            seen.insert(message_dedup_key(inserted, None));
            last_sort_key = Some(message_sort_key(inserted));
        }
    }

    if needs_sort {
        sort_messages(&mut existing);
    }
    existing
}

struct LoadedConversationHeadState {
    key_ring: ConversationKeyRing,
    secret: SharedSecret,
    manifest: ConversationManifest,
    roster: ConversationRoster,
    head_messages: Vec<FeedMessage>,
    feed_metas: Vec<Option<ParticipantFeedMeta>>,
    member_index: usize,
}

pub struct HeadHydration {
    pub conv: LocalConversation,
    pub member_index: usize,
    pub feed_metas: Vec<Option<ParticipantFeedMeta>>,
}

fn decode_feed_meta(
    raw: Option<Bytes>,
    manifest_key_str: &str,
    member_index: usize,
) -> Option<ParticipantFeedMeta> {
    raw.and_then(|bytes| {
        from_automerge::<ParticipantFeedMeta>(&bytes)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.record",
                    "Failed to decode participant feed meta during hydration",
                    format!("{manifest_key_str}:{member_index}: {e}"),
                );
            })
            .ok()
    })
}

async fn load_member_head_state(
    key: &RecordKey,
    secret: &SharedSecret,
    member_count: usize,
    manifest_key_str: &str,
    budget: &HydrationBudget,
) -> Result<(Vec<Option<Bytes>>, Vec<Option<ParticipantFeedMeta>>)> {
    let (results, dropped) = map_bounded_with_semaphore(0..member_count, Arc::clone(budget), {
        let key = key.clone();
        let manifest_key_str = manifest_key_str.to_owned();
        let secret = secret.clone();
        move |member_index| {
            let key = key.clone();
            let manifest_key_str = manifest_key_str.clone();
            let secret = secret.clone();
            async move {
                let (page, feed_meta_raw) = tokio::try_join!(
                    store::load_opt(
                        &key,
                        member_page_subkey(member_index),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    ),
                    store::load_opt(
                        &key,
                        member_feed_subkey(member_index),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    ),
                )?;
                let feed_meta = decode_feed_meta(feed_meta_raw, &manifest_key_str, member_index);
                Ok::<(usize, Option<Bytes>, Option<ParticipantFeedMeta>), anyhow::Error>((
                    member_index,
                    page,
                    feed_meta,
                ))
            }
        }
    })
    .await;
    if dropped > 0 {
        bail!("member hydration task dropped before completion: {dropped}");
    }
    let mut loaded = results.into_iter().collect::<Result<Vec<_>>>()?;
    loaded.sort_unstable_by_key(|(member_index, _, _)| *member_index);

    let (pages, feed_metas) = loaded
        .into_iter()
        .map(|(_, page, feed_meta)| (page, feed_meta))
        .unzip();
    Ok((pages, feed_metas))
}

async fn load_conversation_head_state(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    guard: &session::SessionGuard,
    budget: &HydrationBudget,
) -> Result<LoadedConversationHeadState> {
    let my_identity_key = my_identity_key.to_owned();
    let member_identity_key = my_identity_key.clone();
    let keypair = keypair.clone();
    let budget = Arc::clone(budget);
    let manifest_key_str = manifest_key_str.to_owned();

    let (key_ring, secret, manifest, roster, head_messages, feed_metas) =
        sync_manager::with_record(&manifest_key, None::<&KeyPair>, |key| async move {
            let key_ring_bytes = store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true)
                .await?
                .context("Key ring subkey empty")?;
            let key_ring: ConversationKeyRing = from_automerge(&key_ring_bytes)?;
            let entry = key_ring
                .find_entry(&my_identity_key)
                .context("Not in key ring")?;
            let secret =
                unwrap_conversation_key(&entry.wrapped_key, &keypair, &key_ring.owner_identity_key)
                    .await?;
            let (manifest_bytes, roster_bytes) = tokio::try_join!(
                store::load_opt(
                    &key,
                    ConversationManifest::SUBKEY,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                ),
                store::load_opt(
                    &key,
                    ConversationRoster::SUBKEY,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                ),
            )?;
            let manifest_bytes = manifest_bytes.context("Manifest subkey empty")?;
            let roster_bytes = roster_bytes.context("Roster subkey empty")?;
            let manifest: ConversationManifest = from_automerge(&manifest_bytes)?;
            let roster: ConversationRoster = from_automerge(&roster_bytes)?;
            let (pages, feed_metas) = load_member_head_state(
                &key,
                &secret,
                roster.members.len(),
                &manifest_key_str,
                &budget,
            )
            .await?;
            Ok((
                key_ring,
                secret,
                manifest,
                roster,
                collect_messages(pages),
                feed_metas,
            ))
        })
        .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let member_index = roster
        .members
        .iter()
        .position(|member| member.identity_key == member_identity_key)
        .context("Current user not present in conversation roster")?;

    Ok(LoadedConversationHeadState {
        key_ring,
        secret,
        manifest,
        roster,
        head_messages,
        feed_metas,
        member_index,
    })
}

fn build_head_hydration(
    mut conv: LocalConversation,
    loaded: LoadedConversationHeadState,
    manifest_key_str: &str,
) -> HeadHydration {
    let LoadedConversationHeadState {
        key_ring,
        secret,
        manifest,
        roster,
        head_messages,
        feed_metas,
        member_index,
    } = loaded;

    conv.manifest = manifest;
    conv.roster = roster;
    conv.key_ring = key_ring;
    conv.set_conv_key(&secret);
    conv.messages = merge_messages(mem::take(&mut conv.messages), head_messages);
    if let Some(feed_meta) = feed_metas.get(member_index).cloned().flatten() {
        conv.my_feed_meta = feed_meta;
    } else {
        warn!(
            "Missing self feed meta during hydration for conversation {manifest_key_str}; keeping local/default state"
        );
    }

    HeadHydration {
        conv,
        member_index,
        feed_metas,
    }
}

pub async fn hydrate_conversation_heads(
    manifest_key: RecordKey,
    manifest_key_str: &str,
    account_id: &str,
    my_identity_key: &str,
    keypair: &veilid_core::KeyPair,
    budget: &Arc<Semaphore>,
) -> Result<HeadHydration> {
    let guard = session::SessionGuard::capture();
    let loaded = load_conversation_head_state(
        manifest_key,
        manifest_key_str,
        my_identity_key,
        keypair,
        &guard,
        budget,
    )
    .await?;

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    let hydrated = build_head_hydration(
        local_store::load_for_account(account_id, manifest_key_str).await?,
        loaded,
        manifest_key_str,
    );

    if !guard.is_current() {
        bail!("session changed during conversation hydration");
    }

    local_store::save_for_account(account_id, manifest_key_str, &hydrated.conv).await?;

    Ok(hydrated)
}
