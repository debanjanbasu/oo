use std::collections::HashMap;

use crate::{
    chat::{
        feed::ParticipantFeedMeta,
        local_store,
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster},
        record,
    },
    session::epoch as session,
    storage::{background_errors::report_nonfatal, merge_under_lock::merge_under_lock},
};
use veilid_core::{RecordKey, SharedSecret, ValueSubkeyRangeSet};

#[path = "watcher_updates_load.rs"]
mod load;

/// Owner subkey count — subkeys 0..2 are owner-only.
const OWNER_SUBKEYS: u32 = 3;

#[derive(Clone, Copy, Default)]
pub(super) struct MemberSubkeyChange {
    pub(super) feed_meta_changed: bool,
    pub(super) page_changed: bool,
}

#[derive(Clone, Default)]
pub(super) struct OwnerUpdates {
    pub(super) manifest: Option<ConversationManifest>,
    pub(super) roster: Option<ConversationRoster>,
    pub(super) key_ring: Option<ConversationKeyRing>,
}

pub(super) struct MemberRemoteUpdate {
    pub(super) member_index: usize,
    pub(super) feed_meta: Option<ParticipantFeedMeta>,
    pub(super) page_raw: Option<Vec<u8>>,
}

pub(super) async fn load_owner_updates(
    manifest_key: &RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    manifest_changed: bool,
    roster_changed: bool,
    key_ring_changed: bool,
) -> OwnerUpdates {
    load::load_owner_updates(
        manifest_key,
        manifest_key_str,
        secret,
        manifest_changed,
        roster_changed,
        key_ring_changed,
    )
    .await
}

pub(super) async fn load_member_updates(
    manifest_key: &RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    member_changes: &HashMap<usize, MemberSubkeyChange>,
) -> Vec<MemberRemoteUpdate> {
    load::load_member_updates(manifest_key, manifest_key_str, secret, member_changes).await
}

pub(super) fn full_conversation_subkeys(member_count: usize) -> ValueSubkeyRangeSet {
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

pub(super) fn member_changes_for_subkeys(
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

pub(super) async fn apply_owner_updates(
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
