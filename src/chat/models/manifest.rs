//! Conversation manifest and roster models for group/direct chat records.

use std::collections::BTreeMap;

use crate::helpers::async_utils::now_epoch_millis;
use autosurgeon::{Hydrate, Reconcile};

/// A type that occupies a specific subkey in a conversation SMPL record.
///
/// Owner subkeys (0–2): manifest, roster, key ring.
/// Member subkeys (3+): feed meta + head page per member.
pub trait ConvSubkey: Reconcile + Hydrate + Default {
    /// Subkey index within the SMPL record.
    const SUBKEY: u32;
}

/// Owner subkey indices within the SMPL record.
const SUBKEY_MANIFEST: u32 = 0;
const SUBKEY_ROSTER: u32 = 1;
const SUBKEY_KEY_RING: u32 = 2;

// ── Enums ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum ConversationKind {
    #[default]
    Direct,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MemberRole {
    Owner,
    Admin,
    #[default]
    Member,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MemberStatus {
    #[default]
    Invited,
    Active,
    Removed,
    Left,
}

// ── Structs ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct MemberEntry {
    pub username: String,
    pub identity_key: String,
    pub role: MemberRole,
    pub status: MemberStatus,
    pub joined_at: u64,
    pub accepted_seq_end: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationManifest {
    pub title: String,
    pub kind: ConversationKind,
    pub owner_identity_key: String,
    pub created_at: u64,
}

impl ConversationManifest {
    pub fn new_direct(owner_key: &str, other_username: &str) -> Self {
        Self {
            title: other_username.to_string(),
            kind: ConversationKind::Direct,
            owner_identity_key: owner_key.to_string(),
            created_at: now_epoch_millis(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationRoster {
    pub members: Vec<MemberEntry>,
    pub last_updated: u64,
}

/// A single entry in the conversation key ring.
///
/// Contains a member's identity key and the conversation key wrapped
/// (AEAD-encrypted) with the DH secret between the owner and that member.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct KeyRingEntry {
    pub identity_key: String,
    pub wrapped_key: Vec<u8>,
}

/// Key ring for a conversation — distributes the shared symmetric key
/// to each member via per-member DH wrapping.
#[derive(Debug, Clone, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ConversationKeyRing {
    pub entries: BTreeMap<String, KeyRingEntry>,
    pub owner_identity_key: String,
}

impl ConversationKeyRing {
    /// Finds the wrapped key for a given identity key.
    pub fn find_entry(&self, identity_key: &str) -> Option<&KeyRingEntry> {
        self.entries.get(identity_key)
    }
}

impl ConversationRoster {
    pub fn add_member(&mut self, entry: MemberEntry) {
        if self
            .members
            .iter()
            .any(|m| m.identity_key == entry.identity_key)
        {
            return;
        }
        self.last_updated = now_epoch_millis();
        self.members.push(entry);
    }
}

// ── ConvSubkey implementations ────────────────────────────────────────────

impl ConvSubkey for ConversationManifest {
    const SUBKEY: u32 = SUBKEY_MANIFEST;
}

impl ConvSubkey for ConversationRoster {
    const SUBKEY: u32 = SUBKEY_ROSTER;
}

impl ConvSubkey for ConversationKeyRing {
    const SUBKEY: u32 = SUBKEY_KEY_RING;
}
