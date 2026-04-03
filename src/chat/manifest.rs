//! Conversation manifest and roster models for group/direct chat records.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
    },
    models::generated::group_chat_capnp,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within the manifest record for conversation metadata.
pub const SUBKEY_MANIFEST: u32 = 0;

/// Subkey within the manifest record for the member roster.
pub const SUBKEY_ROSTER: u32 = 1;

/// Subkey within the manifest record for the member key ring.
pub const SUBKEY_KEY_RING: u32 = 2;

/// Current schema version for `ConversationManifest`.
const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// Current schema version for `ConversationRoster`.
const ROSTER_SCHEMA_VERSION: u32 = 1;

// ── Enums ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum ConversationKind {
    #[default]
    Direct,
    Group,
}

capnp_enum_convert!(ConversationKind => group_chat_capnp::ConversationKind {
    Direct,
    Group,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MemberRole {
    Owner,
    Admin,
    #[default]
    Member,
}

capnp_enum_convert!(MemberRole => group_chat_capnp::MemberRole {
    Owner,
    Admin,
    Member,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reconcile, Hydrate)]
pub enum MemberStatus {
    #[default]
    Invited,
    Active,
    Removed,
    Left,
}

capnp_enum_convert!(MemberStatus => group_chat_capnp::MemberStatus {
    Invited,
    Active,
    Removed,
    Left,
});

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

#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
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

#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ConversationRoster {
    pub members: Vec<MemberEntry>,
    pub last_updated: u64,
}

/// A single entry in the conversation key ring.
///
/// Contains a member's identity key and the conversation key wrapped
/// (AEAD-encrypted) with the DH secret between the owner and that member.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct KeyRingEntry {
    pub identity_key: String,
    pub wrapped_key: Vec<u8>,
}

/// Key ring for a conversation — distributes the shared symmetric key
/// to each member via per-member DH wrapping.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ConversationKeyRing {
    pub entries: Vec<KeyRingEntry>,
}

impl ConversationKeyRing {
    /// Finds the wrapped key for a given identity key.
    pub fn find_entry(&self, identity_key: &str) -> Option<&KeyRingEntry> {
        self.entries.iter().find(|e| e.identity_key == identity_key)
    }
}

impl ConversationRoster {
    pub fn add_member(&mut self, entry: MemberEntry) {
        if self.members.iter().any(|m| m.identity_key == entry.identity_key) {
            return;
        }
        self.last_updated = now_epoch_millis();
        self.members.push(entry);
    }

}

// ── Cap'n Proto helpers ────────────────────────────────────────────────────

pub fn pack_manifest(m: &ConversationManifest) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ConversationManifest>(|mut root| {
        root.schema_version().set(MANIFEST_SCHEMA_VERSION);
        root.title().set_str(&m.title);
        root.kind().set(m.kind.into());
        root.owner_identity_key().set_str(&m.owner_identity_key);
        root.created_at().set(m.created_at);
    })
}

pub fn unpack_manifest(bytes: &[u8]) -> Result<(ConversationManifest, u32)> {
    unpack::<group_chat_capnp::ConversationManifest, _>(bytes, |root| {
        Ok((
            ConversationManifest {
                title: root.title().get().as_str()?.to_string(),
                kind: ConversationKind::from(root.kind()?),
                owner_identity_key: root.owner_identity_key().get().as_str()?.to_string(),
                created_at: root.created_at(),
            },
            root.schema_version(),
        ))
    })
}

pub fn pack_roster(r: &ConversationRoster) -> Result<Vec<u8>> {
    pack::<group_chat_capnp::ConversationRoster>(|mut root| {
        root.schema_version().set(ROSTER_SCHEMA_VERSION);
        root.last_updated().set(r.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = r.members.len() as u32;
        let mut members = root.members().init(len);
        for (i, member) in r.members.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut e = members.at(idx).get();
            e.username().set_str(&member.username);
            e.identity_key().set_str(&member.identity_key);
            e.role().set(member.role.into());
            e.status().set(member.status.into());
            e.joined_at().set(member.joined_at);
            e.accepted_seq_end().set(member.accepted_seq_end);
        }
    })
}

pub fn unpack_roster(bytes: &[u8]) -> Result<(ConversationRoster, u32)> {
    unpack::<group_chat_capnp::ConversationRoster, _>(bytes, |root| {
        let entries = root.members().get();
        let mut members = Vec::with_capacity(entries.len() as usize);
        for i in 0..entries.len() {
            let e = entries.at(i);
            members.push(MemberEntry {
                username: e.username().get().as_str()?.to_string(),
                identity_key: e.identity_key().get().as_str()?.to_string(),
                role: MemberRole::from(e.role()?),
                status: MemberStatus::from(e.status()?),
                joined_at: e.joined_at(),
                accepted_seq_end: e.accepted_seq_end(),
            });
        }
        Ok((
            ConversationRoster {
                members,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}


