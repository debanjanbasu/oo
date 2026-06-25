//! Chat DHT record CRUD — SMPL conversation record operations.
//!
//! Each conversation uses a single SMPL (multi-writer) DHT record. The owner
//! gets subkeys 0–2 (manifest, roster, key ring). Each member gets 2
//! subkeys (feed meta, head message page) at offset `3 + member_index * 2`.

pub mod bootstrap;
pub mod feed_sync;
pub mod hydration;
pub mod pending_archives;

mod archive_backfill;
mod failed_hydrations;
mod hydrate_all;
mod sync_ctx;

use anyhow::Result;
use veilid_core::{BareMemberId, ValueSubkeyRangeSet};

use crate::chat::models::manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest};
use crate::veilid::core::parse_record_key;

// ── Shared constants ────────────────────────────────────────────────────

/// Owner subkey count in the SMPL schema (manifest, roster, key ring).
pub const OWNER_SUBKEY_COUNT: u16 = 3;

/// Subkeys per member (feed meta + head message page).
pub const MEMBER_SUBKEY_COUNT: u16 = 2;

// ── Shared helpers ──────────────────────────────────────────────────────

/// Computes the feed meta subkey for a member at the given roster index.
// SAFETY: Subkey indices are bounded by SMPL schema limits (max ~32 members); well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_feed_subkey(member_index: usize) -> u32 {
    OWNER_SUBKEY_COUNT as u32 + (member_index as u32) * MEMBER_SUBKEY_COUNT as u32
}

/// Computes the head page subkey for a member at the given roster index.
// SAFETY: Subkey indices are bounded by SMPL schema limits (max ~32 members); well under u32::MAX.
#[allow(clippy::cast_possible_truncation)]
pub const fn member_page_subkey(member_index: usize) -> u32 {
    member_feed_subkey(member_index) + 1
}

/// Derives a `BareMemberId` from an identity key string.
///
/// Veilid public keys are 32 bytes = `MEMBER_ID_LENGTH`, so the raw key bytes
/// are the member ID (identity mapping, no hashing).
fn identity_to_member_id(identity_key: &str) -> Result<BareMemberId> {
    let rk =
        parse_record_key(identity_key).map_err(|e| anyhow::anyhow!("invalid identity key: {e}"))?;
    Ok(BareMemberId::new(rk.ref_value().ref_key().as_ref()))
}

/// Full subkey range covering every owner subkey (manifest, roster, key ring)
/// and every member's feed meta + head page subkeys.
///
/// Used when we need to (re-)watch the entire conversation record — e.g. on
/// full resync, watch renewal, or new-member join. Returns a single
/// contiguous range when there are no members (owner subkeys only).
pub fn full_conversation_subkeys(member_count: usize) -> ValueSubkeyRangeSet {
    let owner = ValueSubkeyRangeSet::single_range(
        ConversationManifest::SUBKEY,
        ConversationKeyRing::SUBKEY,
    );
    if member_count == 0 {
        return owner;
    }
    owner.union(&ValueSubkeyRangeSet::single_range(
        member_feed_subkey(0),
        member_page_subkey(member_count - 1),
    ))
}

/// Subkey range covering owner subkeys and all member subkeys EXCEPT the
/// local member's feed+page, filtering self-echoes at the Veilid watch layer.
///
/// Falls back to [`full_conversation_subkeys`] when `local_member_index` is
/// out of range (defensive; should not happen with a healthy roster).
pub fn remote_member_subkeys(member_count: usize, local_member_index: usize) -> ValueSubkeyRangeSet {
    let owner = ValueSubkeyRangeSet::single_range(
        ConversationManifest::SUBKEY,
        ConversationKeyRing::SUBKEY,
    );
    if member_count == 0 || local_member_index >= member_count {
        return full_conversation_subkeys(member_count);
    }

    let mut result = owner;

    // Members before local
    if local_member_index > 0 {
        result = result.union(&ValueSubkeyRangeSet::single_range(
            member_feed_subkey(0),
            member_page_subkey(local_member_index - 1),
        ));
    }

    // Members after local
    if local_member_index < member_count - 1 {
        result = result.union(&ValueSubkeyRangeSet::single_range(
            member_feed_subkey(local_member_index + 1),
            member_page_subkey(member_count - 1),
        ));
    }

    result
}

// ── Re-exports (preserve public API) ────────────────────────────────────

pub use bootstrap::{bootstrap_conversation_dht, build_local_conversation};
pub use failed_hydrations::{retry_failed_hydrations, store_failed_hydrations};
pub use feed_sync::{
    load_roster, sync_conv_feed, sync_conv_key_ring, sync_conv_manifest, sync_conv_roster,
};
pub use hydrate_all::hydrate_all_conversations;
