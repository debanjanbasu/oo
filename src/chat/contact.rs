//! Chat contact models and DHT sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
        sync::store_trait::{impl_dht_syncable, DhtSyncableChild, MergeableByKey},
    },
    models::{generated::chat_capnp, pending_operation::OpType},
    identity::models::FeatureId,
    compression::codec::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within contacts child record for the contact list.
pub const CONTACTS_SUBKEY: u32 = 0;

/// Expected subkeys for the contacts child DHT record.
pub const CONTACTS_EXPECTED_SUBKEYS: u16 = 1;

/// Current schema version for the `ChatContactList` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum ContactStatus {
    Pending,
    Active,
    Blocked,
}

capnp_enum_convert!(ContactStatus => chat_capnp::ContactStatus {
    Pending,
    Active,
    Blocked,
});

/// A chat contact entry.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChatContact {
    pub username: String,
    pub dht_key: String,
    pub display_name: String,
    pub conversation_record_key: String,
    pub status: ContactStatus,
    pub added_at: u64,
    pub updated_at: u64,
}

impl ChatContact {
    pub fn new(username: &str, dht_key: &str, display_name: &str) -> Self {
        let now = now_epoch_millis();
        Self {
            username: username.to_string(),
            dht_key: dht_key.to_string(),
            display_name: display_name.to_string(),
            conversation_record_key: String::new(),
            status: ContactStatus::Pending,
            added_at: now,
            updated_at: now,
        }
    }

}

/// List of chat contacts.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ContactList {
    pub contacts: Vec<ChatContact>,
    pub last_updated: u64,
}

impl ContactList {
    pub fn add_contact(&mut self, contact: ChatContact) {
        if self.contacts.iter().any(|c| c.dht_key == contact.dht_key) {
            return;
        }
        self.last_updated = now_epoch_millis();
        self.contacts.push(contact);
    }

    pub fn find_by_username(&self, username: &str) -> Option<&ChatContact> {
        self.contacts.iter().find(|c| c.username == username)
    }
}

impl MergeableByKey for ContactList {
    type Item = ChatContact;
    type Key = String;

    fn items(&self) -> &[Self::Item] {
        &self.contacts
    }

    fn items_mut(&mut self) -> &mut Vec<Self::Item> {
        &mut self.contacts
    }

    fn item_key(item: &Self::Item) -> Self::Key {
        item.dht_key.clone()
    }

    fn item_timestamp(item: &Self::Item) -> u64 {
        item.updated_at.max(item.added_at)
    }

    fn sort_items(items: &mut [Self::Item]) {
        items.sort_by_key(|c| c.added_at);
    }

    fn last_updated(&self) -> u64 {
        self.last_updated
    }

    fn set_last_updated(&mut self, ts: u64) {
        self.last_updated = ts;
    }
}

impl DhtSyncableChild for ContactList {
    fn feature_id() -> FeatureId { FeatureId::new("contacts") }
    const CHILD_SUBKEYS: u16 = CONTACTS_EXPECTED_SUBKEYS;
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ContactList {
    table: "oo_chat_contacts",
    cols: 1,
    col: 0,
    subkey: CONTACTS_SUBKEY,
    domain: CompressionDomain::Structured,
    op_type: OpType::ChatContacts,
    schema_version: SCHEMA_VERSION,
    type_name: "ChatContactList",
    pack: pack_contact_list,
    unpack: unpack_contact_list,
});

// ── SyncModel ───────────────────────────────────────────────────────────

impl crate::sync::model::SyncModel for ContactList {
    const ID: &'static str = "contacts";
    const DISPLAY_NAME: &'static str = "ChatContactList";
    const SCHEMA_VERSION: u32 = SCHEMA_VERSION;
    const CHILD_SUBKEYS: u16 = CONTACTS_EXPECTED_SUBKEYS;
    const SUBKEY: u32 = CONTACTS_SUBKEY;

    fn pack(&self) -> Result<Vec<u8>> { pack_contact_list(self) }
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> { unpack_contact_list(bytes) }
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_contact_list(list: &ContactList) -> Result<Vec<u8>> {
    pack::<chat_capnp::ChatContactList>(|mut root| {
        root.schema_version().set(SCHEMA_VERSION);
        root.last_updated().set(list.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = list.contacts.len() as u32;
        let mut contacts = root.contacts().init(len);
        for (i, contact) in list.contacts.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = contacts.at(idx).get();
            entry.id().set_str(&contact.dht_key);
            entry.username().set_str(&contact.username);
            entry.dht_key().set_str(&contact.dht_key);
            entry.display_name().set_str(&contact.display_name);
            entry
                .conversation_record_key()
                .set_str(&contact.conversation_record_key);
            entry.status().set(contact.status.into());
            entry.added_at().set(contact.added_at);
            entry.updated_at().set(contact.updated_at);
        }
    })
}

fn unpack_contact_list(bytes: &[u8]) -> Result<(ContactList, u32)> {
    unpack::<chat_capnp::ChatContactList, _>(bytes, |root| {
        let contacts_capnp = root.contacts().get();
        let mut contacts = Vec::with_capacity(contacts_capnp.len() as usize);
        for i in 0..contacts_capnp.len() {
            let c = contacts_capnp.at(i);
            contacts.push(ChatContact {
                username: c.username().get().as_str()?.to_string(),
                dht_key: c.dht_key().get().as_str()?.to_string(),
                display_name: c.display_name().get().as_str()?.to_string(),
                conversation_record_key: c.conversation_record_key().get().as_str()?.to_string(),
                status: c.status()?.into(),
                added_at: c.added_at(),
                updated_at: c.updated_at(),
            });
        }
        Ok((
            ContactList {
                contacts,
                last_updated: root.last_updated(),
            },
            root.schema_version(),
        ))
    })
}
