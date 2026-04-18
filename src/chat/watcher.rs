//! Chat-specific DHT change handling for SMPL conversation records.
//!
//! Handles `ValueChange` events for conversation records. Owner subkeys
//! (0–2) trigger manifest/roster/key-ring updates. Member subkeys
//! trigger feed-meta + head-page refresh, with targeted archive backfill
//! handed off to background hydration when feed metadata indicates gaps.

use std::{
    collections::{HashMap, HashSet},
    mem,
    sync::Arc,
};

use anyhow::Result;
use dioxus::logger::tracing::warn;
use veilid_core::{SharedSecret, ValueSubkeyRangeSet};

use crate::{
    CONVERSATION_META,
    chat::{
        conversation::{self, ConversationMetaSnapshot},
        feed::{FeedMessage, MessagePage, ParticipantFeedMeta},
        local_store,
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster, MemberStatus,
        },
        record,
    },
    compression::codec::CompressionDomain,
    helpers::{async_utils::now_epoch_millis, store_lock::lock_store},
    session::epoch as session,
    storage::{
        automerge::from_automerge, background_errors::report_nonfatal,
        merge_under_lock::merge_under_lock,
    },
    user::ctx::UserCtx,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

/// Owner subkey count — subkeys 0..2 are owner-only.
const OWNER_SUBKEYS: u32 = 3;

#[derive(Clone, Copy, Default)]
struct MemberSubkeyChange {
    feed_meta_changed: bool,
    page_changed: bool,
}

#[derive(Clone, Default)]
struct OwnerUpdates {
    manifest: Option<ConversationManifest>,
    roster: Option<ConversationRoster>,
    key_ring: Option<ConversationKeyRing>,
}

struct MemberRemoteUpdate {
    member_index: usize,
    feed_meta: Option<ParticipantFeedMeta>,
    page_raw: Option<Vec<u8>>,
}

const fn member_can_merge(status: MemberStatus) -> bool {
    matches!(status, MemberStatus::Active)
}

fn dedup_key(msg: &FeedMessage, sender_identity: &str) -> String {
    if msg.msg_id.is_empty() {
        format!("{}:{sender_identity}", msg.seq)
    } else {
        msg.msg_id.clone()
    }
}

fn full_conversation_subkeys(member_count: usize) -> ValueSubkeyRangeSet {
    let owner = ValueSubkeyRangeSet::single_range(
        ConversationManifest::SUBKEY,
        ConversationKeyRing::SUBKEY,
    );
    if member_count == 0 {
        return owner;
    }
    owner.union(&ValueSubkeyRangeSet::single_range(
        record::member_feed_subkey(0),
        record::member_page_subkey(member_count - 1),
    ))
}

fn member_changes_for_subkeys(
    changed_subkeys: &ValueSubkeyRangeSet,
) -> HashMap<usize, MemberSubkeyChange> {
    let mut changes = HashMap::<usize, MemberSubkeyChange>::new();
    for subkey in changed_subkeys.iter() {
        if subkey < OWNER_SUBKEYS {
            continue;
        }
        let member_index = ((subkey - OWNER_SUBKEYS) / 2) as usize;
        let change = changes.entry(member_index).or_default();
        if (subkey - OWNER_SUBKEYS).is_multiple_of(2) {
            change.feed_meta_changed = true;
        } else {
            change.page_changed = true;
        }
    }
    changes
}

fn archive_backfill_needed(
    messages: &[FeedMessage],
    sender_username: &str,
    feed_meta: &ParticipantFeedMeta,
) -> bool {
    if feed_meta.archive_key.is_empty() {
        return false;
    }

    let mut min_seq = None;
    let mut max_seq = 0u64;
    for msg in messages
        .iter()
        .filter(|msg| msg.sender_username == sender_username)
    {
        min_seq = Some(min_seq.map_or(msg.seq, |current: u64| current.min(msg.seq)));
        max_seq = max_seq.max(msg.seq);
    }

    let Some(min_seq) = min_seq else {
        return true;
    };

    min_seq > 1 || max_seq.saturating_add(1) < feed_meta.head_page_start_seq
}

fn decode_manifest(raw: Option<Vec<u8>>, manifest_key_str: &str) -> Option<ConversationManifest> {
    raw.and_then(|raw| {
        from_automerge::<ConversationManifest>(&raw)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.watcher",
                    "Failed to decode remote manifest",
                    format!("{manifest_key_str}: {e}"),
                );
            })
            .ok()
    })
}

fn decode_roster(raw: Option<Vec<u8>>, manifest_key_str: &str) -> Option<ConversationRoster> {
    raw.and_then(|raw| {
        from_automerge::<ConversationRoster>(&raw)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.watcher",
                    "Failed to decode remote roster",
                    format!("{manifest_key_str}: {e}"),
                );
            })
            .ok()
    })
}

fn decode_key_ring(raw: Option<Vec<u8>>, manifest_key_str: &str) -> Option<ConversationKeyRing> {
    raw.and_then(|raw| {
        from_automerge::<ConversationKeyRing>(&raw)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.watcher",
                    "Failed to decode remote key ring",
                    format!("{manifest_key_str}: {e}"),
                );
            })
            .ok()
    })
}

fn decode_feed_meta(
    raw: Option<Vec<u8>>,
    manifest_key_str: &str,
    member_index: usize,
) -> Option<ParticipantFeedMeta> {
    raw.and_then(|raw| {
        from_automerge::<ParticipantFeedMeta>(&raw)
            .inspect_err(|e| {
                report_nonfatal(
                    "chat.watcher",
                    "Failed to decode remote feed meta",
                    format!("{manifest_key_str}:{member_index}: {e}"),
                );
            })
            .ok()
    })
}

async fn load_owner_updates(
    manifest_key: &veilid_core::RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    manifest_changed: bool,
    roster_changed: bool,
    key_ring_changed: bool,
) -> OwnerUpdates {
    let loaded = match sync_manager::with_record(manifest_key.clone(), None, |key| {
        let secret = secret.clone();
        async move {
            let manifest = if manifest_changed {
                store::load_opt(
                    &key,
                    ConversationManifest::SUBKEY,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?
            } else {
                None
            };
            let roster = if roster_changed {
                store::load_opt(
                    &key,
                    ConversationRoster::SUBKEY,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?
            } else {
                None
            };
            let key_ring = if key_ring_changed {
                store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true).await?
            } else {
                None
            };
            Ok((manifest, roster, key_ring))
        }
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load owner subkeys from DHT",
                format!("{manifest_key_str}: {e}"),
            );
            return OwnerUpdates::default();
        }
    };

    OwnerUpdates {
        manifest: decode_manifest(loaded.0, manifest_key_str),
        roster: decode_roster(loaded.1, manifest_key_str),
        key_ring: decode_key_ring(loaded.2, manifest_key_str),
    }
}

async fn load_member_updates(
    manifest_key: &veilid_core::RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    member_changes: &HashMap<usize, MemberSubkeyChange>,
) -> Vec<MemberRemoteUpdate> {
    if member_changes.is_empty() {
        return Vec::new();
    }

    let mut ordered_changes: Vec<_> = member_changes
        .iter()
        .map(|(member_index, change)| (*member_index, *change))
        .collect();
    ordered_changes.sort_unstable_by_key(|(member_index, _)| *member_index);

    let loaded = match sync_manager::with_record(manifest_key.clone(), None, |key| {
        let secret = secret.clone();
        let ordered_changes = ordered_changes.clone();
        async move {
            let mut updates = Vec::with_capacity(ordered_changes.len());
            for (member_index, change) in ordered_changes {
                let feed_meta = if change.feed_meta_changed {
                    store::load_opt(
                        &key,
                        record::member_feed_subkey(member_index),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    )
                    .await?
                } else {
                    None
                };
                let page_raw = if change.feed_meta_changed || change.page_changed {
                    store::load_opt(
                        &key,
                        record::member_page_subkey(member_index),
                        &secret,
                        true,
                        CompressionDomain::Structured,
                    )
                    .await?
                } else {
                    None
                };
                updates.push((member_index, feed_meta, page_raw));
            }
            Ok(updates)
        }
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load member subkeys from DHT",
                format!("{manifest_key_str}: {e}"),
            );
            return Vec::new();
        }
    };

    loaded
        .into_iter()
        .map(
            |(member_index, feed_meta_raw, page_raw)| MemberRemoteUpdate {
                member_index,
                feed_meta: decode_feed_meta(feed_meta_raw, manifest_key_str, member_index),
                page_raw,
            },
        )
        .collect()
}

async fn apply_owner_updates(
    account_id: &str,
    manifest_key_str: &str,
    updates: &OwnerUpdates,
    epoch: u64,
) {
    if !session::is_current(epoch)
        || (updates.manifest.is_none() && updates.roster.is_none() && updates.key_ring.is_none())
    {
        return;
    }

    let updates = updates.clone();
    if let Err(e) = merge_under_lock(
        manifest_key_str.as_bytes(),
        || async { local_store::load_for_account(account_id, manifest_key_str).await },
        |conv| {
            let mut changed = updates.manifest.is_some();
            if let Some(manifest) = updates.manifest.clone() {
                conv.manifest = manifest;
            }
            if let Some(roster) = updates.roster.clone() {
                conv.roster = roster;
                changed = true;
            }
            if let Some(key_ring) = updates.key_ring.clone() {
                conv.key_ring = key_ring;
                changed = true;
            }
            changed.then_some(())
        },
        |conv| async move {
            local_store::save_for_account_owned(account_id, manifest_key_str, conv).await
        },
    )
    .await
    {
        report_nonfatal(
            "chat.watcher",
            "Failed to save owner subkey updates locally",
            format!("{manifest_key_str}: {e}"),
        );
    }
}

async fn merge_remote_page(
    account_id: &str,
    manifest_key_str: &str,
    roster: &ConversationRoster,
    member_index: usize,
    raw: &[u8],
    epoch: u64,
) {
    let remote_page = match from_automerge::<MessagePage>(raw) {
        Ok(page) => page,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to decode remote page (skipped)",
                format!("{manifest_key_str}:{member_index}: {e}"),
            );
            return;
        }
    };
    merge_remote_page_model(
        account_id,
        manifest_key_str,
        roster,
        member_index,
        remote_page,
        epoch,
    )
    .await;
}

fn normalize_remote_page(
    manifest_key_str: &str,
    expected_username: &str,
    remote_page: &mut MessagePage,
) {
    for msg in &mut remote_page.messages {
        if msg.sender_username != expected_username {
            warn!(
                "Normalized remote sender username {} to roster member {} for conversation {}",
                msg.sender_username, expected_username, manifest_key_str,
            );
            expected_username.clone_into(&mut msg.sender_username);
        }
    }
}

async fn merge_page_messages(
    account_id: &str,
    manifest_key_str: &str,
    roster: &ConversationRoster,
    expected_identity: &str,
    remote_page: &MessagePage,
) -> Result<Option<FeedMessage>> {
    merge_under_lock(
        manifest_key_str.as_bytes(),
        || async { local_store::load_for_account(account_id, manifest_key_str).await },
        |conv| {
            let sender_identities: HashMap<&str, &str> = roster
                .members
                .iter()
                .map(|member| (member.username.as_str(), member.identity_key.as_str()))
                .collect();
            let mut local_page = conv.as_message_page();
            let mut seen: HashSet<String> = HashSet::with_capacity(
                local_page
                    .messages
                    .len()
                    .saturating_add(remote_page.messages.len()),
            );
            seen.extend(local_page.messages.iter().map(|msg| {
                let sender_identity = sender_identities
                    .get(msg.sender_username.as_str())
                    .copied()
                    .unwrap_or(msg.sender_username.as_str());
                dedup_key(msg, sender_identity)
            }));
            let mut changed = false;
            let mut needs_sort = false;
            for msg in &remote_page.messages {
                if seen.insert(dedup_key(msg, expected_identity)) {
                    if local_page
                        .messages
                        .last()
                        .is_some_and(|last| msg.timestamp < last.timestamp)
                    {
                        needs_sort = true;
                    }
                    local_page.messages.push(msg.clone());
                    local_page.page_seq_end = local_page.page_seq_end.max(msg.seq);
                    changed = true;
                }
            }

            if changed {
                if needs_sort {
                    local_page.messages.sort_by_key(|msg| msg.timestamp);
                }
                conv.messages = mem::take(&mut local_page.messages);
                return conv.messages.last().cloned();
            }

            None
        },
        |conv| async move {
            local_store::save_for_account_owned(account_id, manifest_key_str, conv).await
        },
    )
    .await
}

fn touch_last_feed_update(manifest_key_str: &str) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(Arc::from(manifest_key_str))
            .or_insert_with(ConversationMetaSnapshot::default);
        entry.last_feed_update = now_epoch_millis();
    });
}

async fn merge_remote_page_model(
    account_id: &str,
    manifest_key_str: &str,
    roster: &ConversationRoster,
    member_index: usize,
    mut remote_page: MessagePage,
    epoch: u64,
) {
    let Some(member) = roster.members.get(member_index) else {
        report_nonfatal(
            "chat.watcher",
            "Received page for unknown roster slot",
            format!("{manifest_key_str}:{member_index}"),
        );
        return;
    };
    if !member_can_merge(member.status) {
        warn!(
            "Dropped page from inactive member {} in conversation {}",
            member.identity_key, manifest_key_str,
        );
        return;
    }

    let expected_identity = member.identity_key.clone();
    normalize_remote_page(manifest_key_str, &member.username, &mut remote_page);
    if !session::is_current(epoch) {
        return;
    }

    let preview_page = remote_page.clone();
    let last_msg = match merge_page_messages(
        account_id,
        manifest_key_str,
        roster,
        &expected_identity,
        &remote_page,
    )
    .await
    {
        Ok(Some(last_msg)) => last_msg,
        Ok(None) => return,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to save merged page",
                format!("{manifest_key_str}: {e}"),
            );
            return;
        }
    };
    if !session::is_current(epoch) {
        return;
    }

    touch_last_feed_update(manifest_key_str);
    conversation::update_conversation_preview(
        manifest_key_str,
        &last_msg.content,
        last_msg.timestamp,
        Some(&preview_page),
    )
    .await;
}

async fn maybe_backfill_member_archives(
    account_id: String,
    manifest_key_str: String,
    roster: ConversationRoster,
    member_index: usize,
    feed_meta: ParticipantFeedMeta,
    secret: SharedSecret,
    epoch: u64,
) {
    if !session::is_current(epoch) || feed_meta.archive_key.is_empty() {
        return;
    }
    let Some(member) = roster.members.get(member_index) else {
        return;
    };
    if !member_can_merge(member.status) {
        return;
    }

    match record::hydration::load_archive_chain(&feed_meta.archive_key, &secret).await {
        Ok(messages) => {
            if !session::is_current(epoch) || messages.is_empty() {
                return;
            }
            let archive_page = MessagePage {
                page_seq_start: messages.first().map_or(0, |msg| msg.seq),
                page_seq_end: messages.last().map_or(0, |msg| msg.seq),
                messages,
            };
            merge_remote_page_model(
                &account_id,
                &manifest_key_str,
                &roster,
                member_index,
                archive_page,
                epoch,
            )
            .await;
        }
        Err(e) => report_nonfatal(
            "chat.watcher",
            "Failed to backfill member archive",
            format!("{manifest_key_str}:{member_index}: {e}"),
        ),
    }
}

async fn handle_feed_meta_change(
    account_id: &str,
    manifest_key_str: &str,
    roster: &ConversationRoster,
    member_index: usize,
    feed_meta: ParticipantFeedMeta,
    secret: &SharedSecret,
    epoch: u64,
) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    let Some(member) = roster.members.get(member_index) else {
        report_nonfatal(
            "chat.watcher",
            "Received feed meta for unknown roster slot",
            format!("{manifest_key_str}:{member_index}"),
        );
        return;
    };
    if !session::is_current(epoch) {
        return;
    }

    let expected_identity = member.identity_key.clone();
    let expected_username = member.username.clone();
    let _guard = lock_store(manifest_key_str.as_bytes()).await;
    if !session::is_current(epoch) {
        return;
    }

    let mut conv = match local_store::load_for_account(account_id, manifest_key_str).await {
        Ok(conv) => conv,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load conversation while applying feed meta",
                format!("{manifest_key_str}: {e}"),
            );
            return;
        }
    };

    let changed = expected_identity == *ctx.dht_key && conv.my_feed_meta != feed_meta;
    if changed {
        conv.my_feed_meta = feed_meta.clone();
    }
    let needs_backfill = member_can_merge(member.status)
        && archive_backfill_needed(&conv.messages, &expected_username, &feed_meta);

    if changed
        && let Err(e) = local_store::save_for_account(account_id, manifest_key_str, &conv).await
    {
        report_nonfatal(
            "chat.watcher",
            "Failed to save feed meta update locally",
            format!("{manifest_key_str}: {e}"),
        );
        return;
    }

    if !needs_backfill || !session::is_current(epoch) {
        return;
    }

    let account_id = account_id.to_owned();
    let manifest_key_str = manifest_key_str.to_owned();
    let roster = roster.clone();
    let secret = secret.clone();
    session::spawn_session_scoped(async move {
        maybe_backfill_member_archives(
            account_id,
            manifest_key_str,
            roster,
            member_index,
            feed_meta,
            secret,
            epoch,
        )
        .await;
    });
}

/// Handle `ValueChange` for a conversation SMPL record.
///
/// Dispatches by subkey: owner subkeys (0–2) for manifest/roster/key-ring
/// changes, member subkeys for feed meta + head page changes.
pub async fn handle_conversation_change(
    manifest_key_str: String,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    let Some(ctx) = UserCtx::try_current() else {
        return;
    };
    if !session::is_current(epoch) {
        return;
    }

    let guard = session::SessionGuard::capture();
    let conv = match local_store::load_for_account(&ctx.account_id, &manifest_key_str).await {
        Ok(conv) if conv.has_conv_key() => conv,
        _ => return,
    };
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    let Ok(manifest_key) = parse_record_key(&manifest_key_str) else {
        return;
    };
    let secret = conv.conv_secret();
    let is_full_resync = changed_subkeys.is_empty();
    let effective_subkeys = if is_full_resync {
        full_conversation_subkeys(conv.roster.members.len())
    } else {
        changed_subkeys
    };

    let manifest_changed = effective_subkeys.contains(ConversationManifest::SUBKEY);
    let roster_changed = effective_subkeys.contains(ConversationRoster::SUBKEY);
    let key_ring_changed = effective_subkeys.contains(ConversationKeyRing::SUBKEY);

    let owner_updates = if manifest_changed || roster_changed || key_ring_changed {
        load_owner_updates(
            &manifest_key,
            &manifest_key_str,
            &secret,
            manifest_changed,
            roster_changed,
            key_ring_changed,
        )
        .await
    } else {
        OwnerUpdates::default()
    };
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    let effective_roster = owner_updates
        .roster
        .clone()
        .unwrap_or_else(|| conv.roster.clone());
    let member_changes = if is_full_resync || roster_changed {
        (0..effective_roster.members.len())
            .map(|member_index| {
                (
                    member_index,
                    MemberSubkeyChange {
                        feed_meta_changed: true,
                        page_changed: true,
                    },
                )
            })
            .collect::<HashMap<_, _>>()
    } else {
        member_changes_for_subkeys(&effective_subkeys)
    };

    let member_updates =
        load_member_updates(&manifest_key, &manifest_key_str, &secret, &member_changes).await;
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    apply_owner_updates(&ctx.account_id, &manifest_key_str, &owner_updates, epoch).await;

    for update in member_updates {
        if let Some(page_raw) = update.page_raw.as_deref() {
            merge_remote_page(
                &ctx.account_id,
                &manifest_key_str,
                &effective_roster,
                update.member_index,
                page_raw,
                epoch,
            )
            .await;
        }
        if let Some(feed_meta) = update.feed_meta {
            handle_feed_meta_change(
                &ctx.account_id,
                &manifest_key_str,
                &effective_roster,
                update.member_index,
                feed_meta,
                &secret,
                epoch,
            )
            .await;
        }
        if !guard.is_current() || !session::is_current(epoch) {
            return;
        }
    }
}
