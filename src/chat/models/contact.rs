//! Chat contact models and CRDT sync utilities.

use std::collections::HashMap;

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{capnp_enum_convert, pack, unpack},
    },
    storage::store_trait::CrdtModel,
    user::sync_models::FeatureId,
    models::{generated::chat_capnp, pending_operation::OpType},
    user::ctx::UserCtx,
};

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

/// List of chat contacts, keyed by DHT key.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct ContactList {
    pub contacts: HashMap<String, ChatContact>,
    pub last_updated: u64,
}

impl ContactList {
    pub fn add_contact(&mut self, contact: ChatContact) {
        if let std::collections::hash_map::Entry::Vacant(v) = self.contacts.entry(contact.dht_key.clone()) {
            self.last_updated = now_epoch_millis();
            v.insert(contact);
        }
    }

    pub fn find_by_username(&self, username: &str) -> Option<&ChatContact> {
        self.contacts.values().find(|c| c.username == username)
    }

    pub fn find_by_dht_key(&self, dht_key: &str) -> Option<&ChatContact> {
        self.contacts.get(dht_key)
    }

    pub fn remove_by_dht_key(&mut self, dht_key: &str) -> bool {
        if self.contacts.remove(dht_key).is_some() {
            self.last_updated = now_epoch_millis();
            true
        } else {
            false
        }
    }

    pub async fn persist_and_sync(&self, ctx: &UserCtx) -> Result<()> {
        <Self as CrdtModel>::persist_and_sync(self, ctx).await
    }
}

const CONTACT_SCHEMA_VERSION: u32 = 1;

fn pack_contact_list(list: &ContactList) -> Result<Vec<u8>> {
    pack::<chat_capnp::ChatContactList>(|mut root| {
        root.schema_version().set(CONTACT_SCHEMA_VERSION);
        root.last_updated().set(list.last_updated);
        // SAFETY: Cap'n Proto lists are limited to u32::MAX elements; practical contact counts are far smaller.
        #[allow(clippy::cast_possible_truncation)]
        let len = list.contacts.len() as u32;
        let mut contacts = root.contacts().init(len);
        for (i, contact) in list.contacts.values().enumerate() {
            // SAFETY: Loop index bounded by contacts.len() which fits in u32 (see len above).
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
        // SAFETY: Cap'n Proto list length is u32; converting to usize never truncates (usize ≥ 32 bits).
        #[allow(clippy::cast_possible_truncation)]
        let mut contacts = HashMap::with_capacity(contacts_capnp.len() as usize);
        for i in 0..contacts_capnp.len() {
            let c = contacts_capnp.at(i);
            let contact = ChatContact {
                username: c.username().get().as_str()?.to_string(),
                dht_key: c.dht_key().get().as_str()?.to_string(),
                display_name: c.display_name().get().as_str()?.to_string(),
                conversation_record_key: c.conversation_record_key().get().as_str()?.to_string(),
                status: c.status()?.into(),
                added_at: c.added_at(),
                updated_at: c.updated_at(),
            };
            contacts.insert(contact.dht_key.clone(), contact);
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

impl CrdtModel for ContactList {
    const ID: &'static str = "contacts";
    const DISPLAY_NAME: &'static str = "ContactList";
    const OP_TYPE: OpType = OpType::ChatContacts;
    const SCHEMA_VERSION: u32 = CONTACT_SCHEMA_VERSION;
    fn feature_id() -> FeatureId {
        FeatureId::new("contacts")
    }
    fn pack(&self) -> Result<Vec<u8>> {
        pack_contact_list(self)
    }
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack_contact_list(bytes)
    }
}
