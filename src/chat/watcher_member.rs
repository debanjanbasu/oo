use std::collections::{HashMap, HashSet};

use dioxus::logger::tracing::warn;
use veilid_core::SharedSecret;

use crate::{
    chat::{
        conversation,
        feed::{
            FeedMessage, MessagePage, ParticipantFeedMeta, message_dedup_key, message_seq_bounds,
            message_sort_key, sort_messages,
        },
        local_store,
        manifest::{ConversationRoster, MemberStatus},
        record,
    },
    helpers::store_lock::lock_store,
    session::epoch as session,
    storage::background_errors::report_nonfatal,
};

pub(super) const fn member_can_merge(status: MemberStatus) -> bool {
    matches!(status, MemberStatus::Active)
}

pub(super) fn archive_backfill_needed(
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

pub(super) fn decode_remote_page(
    raw: &[u8],
    manifest_key_str: &str,
    member_index: usize,
) -> Option<MessagePage> {
    crate::storage::automerge::from_automerge::<MessagePage>(raw)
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

pub(super) struct MemberUpdateTarget<'a> {
    pub(super) account_id: &'a str,
    pub(super) manifest_key_str: &'a str,
    pub(super) roster: &'a ConversationRoster,
    pub(super) member_index: usize,
    pub(super) secret: Option<&'a SharedSecret>,
    pub(super) my_identity_key: Option<&'a str>,
    pub(super) epoch: u64,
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

pub(super) async fn apply_member_update(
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
