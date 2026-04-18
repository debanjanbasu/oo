//! Chat-specific DHT change handling for SMPL conversation records.
//!
//! Handles `ValueChange` events for conversation records. Owner subkeys
//! (0–2) trigger manifest/roster/key-ring updates. Member subkeys
//! trigger feed-meta + head-page refresh, with targeted archive backfill
//! handed off to background hydration when feed metadata indicates gaps.

use std::collections::{HashMap, HashSet};

use anyhow::Error;
use dioxus::logger::tracing::warn;
use veilid_core::{SharedSecret, ValueSubkeyRangeSet};

use crate::{
    chat::{
        conversation,
        feed::{
            FeedMessage, MessagePage, ParticipantFeedMeta, message_dedup_key, message_seq_bounds,
            message_sort_key, sort_messages,
        },
        local_store,
        manifest::{
            ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster, MemberStatus,
        },
        record,
    },
    compression::codec::CompressionDomain,
    config,
    helpers::{bounded_concurrency::map_bounded, store_lock::lock_store},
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

    let (results, dropped) = match sync_manager::with_record(manifest_key.clone(), None, |key| {
        let ordered_changes = ordered_changes.clone();
        let secret = secret.clone();
        async move {
            Ok::<_, Error>(
                map_bounded(
                    ordered_changes,
                    config::chat::MAX_HYDRATE_CONCURRENCY,
                    move |(member_index, change)| {
                        let key = key.clone();
                        let secret = secret.clone();
                        async move {
                            let feed_meta = if change.feed_meta_changed {
                                store::load_opt(
                                    &key,
                                    record::member_feed_subkey(member_index),
                                    &secret,
                                    true,
                                    CompressionDomain::Structured,
                                )
                                .await
                            } else {
                                Ok(None)
                            };
                            let page_raw = if change.feed_meta_changed || change.page_changed {
                                store::load_opt(
                                    &key,
                                    record::member_page_subkey(member_index),
                                    &secret,
                                    true,
                                    CompressionDomain::Structured,
                                )
                                .await
                            } else {
                                Ok(None)
                            };
                            (
                                member_index,
                                feed_meta.and_then(|feed_meta| {
                                    page_raw.map(|page_raw| (feed_meta, page_raw))
                                }),
                            )
                        }
                    },
                )
                .await,
            )
        }
    })
    .await
    {
        Ok(results) => results,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load member subkeys from DHT",
                format!("{manifest_key_str}: {e}"),
            );
            return Vec::new();
        }
    };
    if dropped > 0 {
        report_nonfatal(
            "chat.watcher",
            "Member subkey load task dropped before completion",
            format!("{manifest_key_str}: dropped={dropped}"),
        );
    }

    let mut updates = Vec::with_capacity(results.len());
    for (member_index, result) in results {
        match result {
            Ok((feed_meta_raw, page_raw)) => updates.push(MemberRemoteUpdate {
                member_index,
                feed_meta: decode_feed_meta(feed_meta_raw, manifest_key_str, member_index),
                page_raw,
            }),
            Err(e) => report_nonfatal(
                "chat.watcher",
                "Failed to load member subkeys from DHT",
                format!("{manifest_key_str}:{member_index}: {e}"),
            ),
        }
    }
    updates.sort_unstable_by_key(|update| update.member_index);
    updates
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

fn decode_remote_page(
    raw: &[u8],
    manifest_key_str: &str,
    member_index: usize,
) -> Option<MessagePage> {
    from_automerge::<MessagePage>(raw)
        .inspect_err(|e| {
            report_nonfatal(
                "chat.watcher",
                "Failed to decode remote page (skipped)",
                format!("{manifest_key_str}:{member_index}: {e}"),
            );
        })
        .ok()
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

fn merge_page_messages_in_place(
    conv: &mut local_store::LocalConversation,
    roster: &ConversationRoster,
    expected_identity: &str,
    remote_page: &MessagePage,
) -> Option<FeedMessage> {
    let sender_identities: HashMap<&str, &str> = roster
        .members
        .iter()
        .map(|member| (member.username.as_str(), member.identity_key.as_str()))
        .collect();
    conv.messages.reserve(remote_page.messages.len());
    let mut seen = HashSet::with_capacity(
        conv.messages
            .len()
            .saturating_add(remote_page.messages.len()),
    );
    for msg in &conv.messages {
        let sender_identity = sender_identities
            .get(msg.sender_username.as_str())
            .copied()
            .unwrap_or(msg.sender_username.as_str());
        seen.insert(message_dedup_key(msg, Some(sender_identity)));
    }

    let mut changed = false;
    let mut needs_sort = false;
    let mut last_sort_key = conv.messages.last().map(message_sort_key);
    for msg in &remote_page.messages {
        if seen.contains(&message_dedup_key(msg, Some(expected_identity))) {
            continue;
        }
        let msg_sort_key = message_sort_key(msg);
        if last_sort_key.is_some_and(|last| msg_sort_key < last) {
            needs_sort = true;
        }
        conv.messages.push(msg.clone());
        if let Some(inserted) = conv.messages.last() {
            seen.insert(message_dedup_key(inserted, Some(expected_identity)));
            last_sort_key = Some(message_sort_key(inserted));
        }
        changed = true;
    }

    if !changed {
        return None;
    }
    if needs_sort {
        sort_messages(&mut conv.messages);
    }
    conv.messages.last().cloned()
}

struct MemberUpdateTarget<'a> {
    account_id: &'a str,
    manifest_key_str: &'a str,
    roster: &'a ConversationRoster,
    member_index: usize,
    secret: Option<&'a SharedSecret>,
    my_identity_key: Option<&'a str>,
    epoch: u64,
}

#[derive(Clone, Copy)]
struct MemberRuntimeContext<'a> {
    expected_identity: &'a str,
    expected_username: &'a str,
    can_merge_page: bool,
}

#[derive(Default)]
struct MemberUpdateOutcome {
    changed: bool,
    last_msg: Option<FeedMessage>,
    preview_page: Option<MessagePage>,
    backfill_feed_meta: Option<ParticipantFeedMeta>,
}

fn resolve_member_update<'a>(
    target: &'a MemberUpdateTarget<'a>,
    remote_page: &mut Option<MessagePage>,
) -> Option<MemberRuntimeContext<'a>> {
    let Some(member) = target.roster.members.get(target.member_index) else {
        report_nonfatal(
            "chat.watcher",
            "Received member update for unknown roster slot",
            format!("{}:{}", target.manifest_key_str, target.member_index),
        );
        return None;
    };

    let can_merge_page = member_can_merge(member.status);
    if let Some(page) = remote_page.as_mut() {
        if can_merge_page {
            normalize_remote_page(target.manifest_key_str, &member.username, page);
        } else {
            warn!(
                "Dropped page from inactive member {} in conversation {}",
                member.identity_key, target.manifest_key_str,
            );
            *remote_page = None;
        }
    }

    Some(MemberRuntimeContext {
        expected_identity: member.identity_key.as_str(),
        expected_username: member.username.as_str(),
        can_merge_page,
    })
}

fn apply_member_update_in_place(
    conv: &mut local_store::LocalConversation,
    roster: &ConversationRoster,
    member: MemberRuntimeContext<'_>,
    remote_page: Option<MessagePage>,
    feed_meta: Option<&ParticipantFeedMeta>,
    my_identity_key: Option<&str>,
) -> MemberUpdateOutcome {
    let last_msg = remote_page.as_ref().and_then(|page| {
        merge_page_messages_in_place(conv, roster, member.expected_identity, page)
    });
    let self_feed_meta_changed =
        if let (Some(feed_meta), Some(my_identity_key)) = (feed_meta, my_identity_key) {
            if member.expected_identity == my_identity_key && conv.my_feed_meta != *feed_meta {
                conv.my_feed_meta = feed_meta.clone();
                true
            } else {
                false
            }
        } else {
            false
        };

    MemberUpdateOutcome {
        changed: last_msg.is_some() || self_feed_meta_changed,
        preview_page: last_msg.is_some().then_some(remote_page).flatten(),
        backfill_feed_meta: feed_meta.and_then(|feed_meta| {
            (member.can_merge_page
                && archive_backfill_needed(&conv.messages, member.expected_username, feed_meta))
            .then(|| feed_meta.clone())
        }),
        last_msg,
    }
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
            let (page_seq_start, page_seq_end) = message_seq_bounds(&messages);
            apply_member_update(
                MemberUpdateTarget {
                    account_id: &account_id,
                    manifest_key_str: &manifest_key_str,
                    roster: &roster,
                    member_index,
                    secret: None,
                    my_identity_key: None,
                    epoch,
                },
                Some(MessagePage {
                    messages,
                    page_seq_start,
                    page_seq_end,
                }),
                None,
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

fn spawn_member_archive_backfill(
    target: &MemberUpdateTarget<'_>,
    feed_meta: ParticipantFeedMeta,
    secret: &SharedSecret,
) {
    let account_id = target.account_id.to_owned();
    let manifest_key_str = target.manifest_key_str.to_owned();
    let roster = target.roster.clone();
    let secret = secret.clone();
    let member_index = target.member_index;
    let epoch = target.epoch;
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

async fn apply_member_update(
    target: MemberUpdateTarget<'_>,
    mut remote_page: Option<MessagePage>,
    feed_meta: Option<ParticipantFeedMeta>,
) {
    if remote_page.is_none() && feed_meta.is_none() {
        return;
    }

    let Some(member) = resolve_member_update(&target, &mut remote_page) else {
        return;
    };
    if !session::is_current(target.epoch) {
        return;
    }

    let guard = lock_store(target.manifest_key_str.as_bytes()).await;
    if !session::is_current(target.epoch) {
        return;
    }

    let mut conv =
        match local_store::load_for_account(target.account_id, target.manifest_key_str).await {
            Ok(conv) => conv,
            Err(e) => {
                report_nonfatal(
                    "chat.watcher",
                    "Failed to load conversation while applying member update",
                    format!("{}: {e}", target.manifest_key_str),
                );
                return;
            }
        };
    let outcome = apply_member_update_in_place(
        &mut conv,
        target.roster,
        member,
        remote_page,
        feed_meta.as_ref(),
        target.my_identity_key,
    );

    if outcome.changed
        && let Err(e) =
            local_store::save_for_account_owned(target.account_id, target.manifest_key_str, conv)
                .await
    {
        report_nonfatal(
            "chat.watcher",
            "Failed to save member update locally",
            format!("{}: {e}", target.manifest_key_str),
        );
        return;
    }
    drop(guard);

    if !session::is_current(target.epoch) {
        return;
    }

    if let (Some(last_msg), Some(preview_page)) = (outcome.last_msg, outcome.preview_page.as_ref())
    {
        conversation::touch_last_feed_update(target.manifest_key_str);
        conversation::update_conversation_preview(
            target.manifest_key_str,
            &last_msg.content,
            last_msg.timestamp,
            Some(preview_page),
        )
        .await;
    }

    if let (Some(feed_meta), Some(secret)) = (outcome.backfill_feed_meta, target.secret) {
        spawn_member_archive_backfill(&target, feed_meta, secret);
    }
}

async fn handle_conversation_change_inner(
    ctx: UserCtx,
    manifest_key_str: &str,
    conv: local_store::LocalConversation,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    if !session::is_current(epoch) {
        return;
    }

    let guard = session::SessionGuard::capture();
    if !guard.is_current() {
        return;
    }

    let Ok(manifest_key) = parse_record_key(manifest_key_str) else {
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
            manifest_key_str,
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
        load_member_updates(&manifest_key, manifest_key_str, &secret, &member_changes).await;
    if !guard.is_current() || !session::is_current(epoch) {
        return;
    }

    apply_owner_updates(&ctx.account_id, manifest_key_str, &owner_updates, epoch).await;

    for update in member_updates {
        let MemberRemoteUpdate {
            member_index,
            feed_meta,
            page_raw,
        } = update;
        apply_member_update(
            MemberUpdateTarget {
                account_id: &ctx.account_id,
                manifest_key_str,
                roster: &effective_roster,
                member_index,
                secret: Some(&secret),
                my_identity_key: Some(ctx.dht_key.as_ref()),
                epoch,
            },
            page_raw
                .as_deref()
                .and_then(|raw| decode_remote_page(raw, manifest_key_str, member_index)),
            feed_meta,
        )
        .await;
        if !guard.is_current() || !session::is_current(epoch) {
            return;
        }
    }
}

pub async fn handle_conversation_change_loaded(
    ctx: UserCtx,
    manifest_key_str: String,
    conv: local_store::LocalConversation,
    changed_subkeys: ValueSubkeyRangeSet,
    epoch: u64,
) {
    if !conv.has_conv_key() {
        return;
    }
    handle_conversation_change_inner(ctx, &manifest_key_str, conv, changed_subkeys, epoch).await;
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

    handle_conversation_change_inner(ctx, &manifest_key_str, conv, changed_subkeys, epoch).await;
}
