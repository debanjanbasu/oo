//! Conversation manifest and roster models for group/direct chat records.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
    },
    models::generated::group_chat_capnp,
    veilid::table_store::Table,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within the manifest record for conversation metadata.
pub const SUBKEY_MANIFEST: u32 = 0;

/// Subkey within the manifest record for the member roster.
pub const SUBKEY_ROSTER: u32 = 1;

/// Expected subkeys for the manifest DHT record (DFLT(4)).
pub const MANIFEST_EXPECTED_SUBKEYS: u16 = 4;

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
    pub feed_key: String,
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

impl ConversationRoster {
    pub fn add_member(&mut self, entry: MemberEntry) {
        if self.members.iter().any(|m| m.username == entry.username) {
            return;
        }
        self.last_updated = now_epoch_millis();
        self.members.push(entry);
    }

    pub fn find_member(&self, username: &str) -> Option<&MemberEntry> {
        self.members.iter().find(|m| m.username == username)
    }

    pub fn find_member_mut(&mut self, username: &str) -> Option<&mut MemberEntry> {
        self.members.iter_mut().find(|m| m.username == username)
    }

    pub fn active_members(&self) -> impl Iterator<Item = &MemberEntry> {
        self.members
            .iter()
            .filter(|m| m.status == MemberStatus::Active)
    }
}

// ── Local storage helpers ──────────────────────────────────────────────────

/// Table name for local manifest data.
const MANIFEST_TABLE: &str = "oo_chat_manifests";
/// Table name for local roster data.
const ROSTER_TABLE: &str = "oo_chat_rosters";

impl ConversationManifest {
    /// Load manifest from local `TableDB`.
    pub async fn load_local_manifest(key: &[u8]) -> Result<Self> {
        let table = Table::open(MANIFEST_TABLE, 1).await?;
        let Some(bytes) = table.load_opt(0, key).await? else {
            return Ok(Self::new_direct("", ""));
        };
        let (manifest, _version) = unpack_manifest(&bytes)?;
        Ok(manifest)
    }

    /// Save manifest to local `TableDB`.
    pub async fn save_local_manifest(&self, key: &[u8]) -> Result<()> {
        let buf = pack_manifest(self)?;
        Table::open(MANIFEST_TABLE, 1).await?.store(0, key, &buf).await
    }
}

impl ConversationRoster {
    /// Load roster from local `TableDB`.
    pub async fn load_local_roster(key: &[u8]) -> Result<Self> {
        let table = Table::open(ROSTER_TABLE, 1).await?;
        let Some(bytes) = table.load_opt(0, key).await? else {
            return Ok(Self::default());
        };
        let (roster, _version) = unpack_roster(&bytes)?;
        Ok(roster)
    }

    /// Save roster to local `TableDB`.
    pub async fn save_local_roster(&self, key: &[u8]) -> Result<()> {
        let buf = pack_roster(self)?;
        Table::open(ROSTER_TABLE, 1).await?.store(0, key, &buf).await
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
            e.feed_key().set_str(&member.feed_key);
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
                feed_key: e.feed_key().get().as_str()?.to_string(),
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
