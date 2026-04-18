//! Single-table local storage for conversations.
//!
//! Replaces 6 separate `TableDB` tables (`oo_chat_manifests`, `oo_chat_rosters`,
//! `oo_chat_key_rings`, `oo_chat_conv_keys`, `oo_chat_feed_meta`,
//! `oo_chat_feed_pages`) with one `oo_conversations` table storing a
//! `LocalConversation` per manifest record key.
//!
//! Uses schema-backed snapshots:
//!   - Column 0: `LocalConversation` Cap'n Proto envelope
//!   - Embedded `Data` payloads are `group_chat.capnp` structs
//!   - Column 1 remains reserved/cleaned for historical dual-format layout

mod codec;
mod crud;
mod pending_invites;

pub use crud::{
    delete_all_for_account, delete_for_account, load, load_for_account, save, save_for_account,
    save_for_account_owned,
};
pub use pending_invites::{
    StoredPendingInvite, delete_all_pending_invites_for_account, delete_pending_invite_for_account,
    load_pending_invites_for_account, store_pending_invite_for_account,
};

use autosurgeon::{Hydrate, Reconcile};

use crate::{
    chat::{
        feed::MessageKind,
        manifest::{ConversationKind, MemberRole, MemberStatus},
    },
    config,
    helpers::capnp::capnp_enum_convert,
    models::generated::group_chat_capnp,
};

/// Single-table name for all conversation data.
const CONV_TABLE: &str = "oo_conversations";

/// Current schema version for the `LocalConversation` Cap'n Proto struct.
const LOCAL_CONV_SCHEMA_VERSION: u32 = 1;
const LOCAL_CONV_TYPE_NAME: &str = "LocalConversation";
const MANIFEST_SCHEMA_VERSION: u32 = 1;
const MANIFEST_TYPE_NAME: &str = "GroupChat.ConversationManifest";
const ROSTER_SCHEMA_VERSION: u32 = 1;
const ROSTER_TYPE_NAME: &str = "GroupChat.ConversationRoster";
const KEY_RING_SCHEMA_VERSION: u32 = 1;
const KEY_RING_TYPE_NAME: &str = "GroupChat.ConversationKeyRing";
const FEED_META_SCHEMA_VERSION: u32 = 1;
const FEED_META_TYPE_NAME: &str = "GroupChat.ParticipantFeedMeta";
const MESSAGE_PAGE_SCHEMA_VERSION: u32 = 1;
const MESSAGE_PAGE_TYPE_NAME: &str = "GroupChat.MessagePage";

capnp_enum_convert!(ConversationKind => group_chat_capnp::ConversationKind {
    Direct,
    Group,
});
capnp_enum_convert!(MemberRole => group_chat_capnp::MemberRole {
    Owner,
    Admin,
    Member,
});
capnp_enum_convert!(MemberStatus => group_chat_capnp::MemberStatus {
    Invited,
    Active,
    Removed,
    Left,
});
capnp_enum_convert!(MessageKind => group_chat_capnp::MessageKind {
    Text,
    System,
});

/// All conversation state cached locally, keyed by manifest record key string.
#[derive(Debug, Clone, Reconcile, Hydrate)]
pub struct LocalConversation {
    pub manifest: crate::chat::manifest::ConversationManifest,
    pub roster: crate::chat::manifest::ConversationRoster,
    pub key_ring: crate::chat::manifest::ConversationKeyRing,
    pub conv_key_bytes: Vec<u8>,
    pub my_feed_meta: crate::chat::feed::ParticipantFeedMeta,
    pub messages: Vec<crate::chat::feed::FeedMessage>,
}

impl Default for LocalConversation {
    fn default() -> Self {
        Self {
            manifest: crate::chat::manifest::ConversationManifest::default(),
            roster: crate::chat::manifest::ConversationRoster::default(),
            key_ring: crate::chat::manifest::ConversationKeyRing::default(),
            conv_key_bytes: vec![0u8; config::crypto::KEY_LEN],
            my_feed_meta: crate::chat::feed::ParticipantFeedMeta::default(),
            messages: Vec::new(),
        }
    }
}

impl LocalConversation {
    /// Creates a `LocalConversation` with the given conversation key.
    pub fn with_conv_key(secret: &veilid_core::SharedSecret) -> Self {
        Self {
            conv_key_bytes: Self::secret_to_bytes(secret),
            ..Self::default()
        }
    }

    /// Sets the conversation key from a `SharedSecret`.
    pub fn set_conv_key(&mut self, secret: &veilid_core::SharedSecret) {
        self.conv_key_bytes = Self::secret_to_bytes(secret);
    }

    fn secret_to_bytes(secret: &veilid_core::SharedSecret) -> Vec<u8> {
        let b = secret.value().bytes();
        let len = b.len().min(config::crypto::KEY_LEN);
        b[..len].to_vec()
    }

    /// Returns the conversation key bytes as a `veilid_core::SharedSecret`.
    pub fn conv_secret(&self) -> veilid_core::SharedSecret {
        let mut arr = [0u8; config::crypto::KEY_LEN];
        let len = self.conv_key_bytes.len().min(config::crypto::KEY_LEN);
        arr[..len].copy_from_slice(&self.conv_key_bytes[..len]);
        veilid_core::SharedSecret::new(
            veilid_core::VALID_CRYPTO_KINDS[0],
            veilid_core::BareSharedSecret::new(&arr),
        )
    }

    pub fn has_conv_key(&self) -> bool {
        self.conv_key_bytes.len() == config::crypto::KEY_LEN
            && self.conv_key_bytes.iter().any(|&b| b != 0)
    }

    /// Wraps a `MessagePage` view over the stored messages.
    pub fn as_message_page(&self) -> super::models::feed::MessagePage {
        let page_seq_end = self.messages.last().map_or(0, |m| m.seq);
        super::models::feed::MessagePage {
            messages: self.messages.clone(),
            page_seq_start: 0,
            page_seq_end,
        }
    }
}

#[derive(Debug, Clone)]
struct DecodedLocalConversation {
    conversation: LocalConversation,
    requires_rewrite: bool,
}
