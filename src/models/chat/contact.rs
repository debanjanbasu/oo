//! Chat contact models and DHT sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, DhtSyncableChild, Mergeable},
    },
    models::{generated::chat_capnp, pending_operation::OpType, sync::SyncPointers},
    veilid::compression::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};

/// Subkey within contacts child record for the contact list.
pub const CONTACTS_SUBKEY: u32 = 0;

/// Expected subkeys for the contacts child DHT record.
pub const CONTACTS_EXPECTED_SUBKEYS: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum ContactStatus {
    Pending,
    Active,
    Blocked,
}

impl From<chat_capnp::ContactStatus> for ContactStatus {
    fn from(s: chat_capnp::ContactStatus) -> Self {
        match s {
            chat_capnp::ContactStatus::Active => Self::Active,
            chat_capnp::ContactStatus::Blocked => Self::Blocked,
            chat_capnp::ContactStatus::Pending => Self::Pending,
        }
    }
}

impl From<ContactStatus> for chat_capnp::ContactStatus {
    fn from(s: ContactStatus) -> Self {
        match s {
            ContactStatus::Active => Self::Active,
            ContactStatus::Blocked => Self::Blocked,
            ContactStatus::Pending => Self::Pending,
        }
    }
}

/// A chat contact entry.
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct ChatContact {
    pub id: String,
    pub username: String,
    pub dht_key: String,
    pub display_name: String,
    pub conversation_record_key: String,
    pub status: ContactStatus,
    pub added_at: u64,
}

impl ChatContact {
    pub fn new(username: &str, dht_key: &str, display_name: &str) -> Self {
        Self {
            id: format!("{username}:{dht_key}"),
            username: username.to_string(),
            dht_key: dht_key.to_string(),
            display_name: display_name.to_string(),
            conversation_record_key: String::new(),
            status: ContactStatus::Pending,
            added_at: now_epoch_millis(),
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
        self.last_updated = contact.added_at;
        self.contacts.push(contact);
    }

    pub fn find_by_username(&self, username: &str) -> Option<&ChatContact> {
        self.contacts.iter().find(|c| c.username == username)
    }
}

impl Mergeable for ContactList {
    fn merge(&mut self, remote: &Self) -> bool {
        if remote.contacts.is_empty() {
            return false;
        }
        let mut changed = false;
        for remote_contact in &remote.contacts {
            if let Some(existing) = self.contacts.iter_mut().find(|c| c.id == remote_contact.id) {
                if remote_contact.added_at > existing.added_at {
                    *existing = remote_contact.clone();
                    changed = true;
                }
            } else {
                self.contacts.push(remote_contact.clone());
                changed = true;
            }
        }
        if changed {
            self.contacts.sort_by_key(|c| c.added_at);
            self.last_updated = now_epoch_millis();
        }
        changed
    }
}

impl DhtSyncableChild for ContactList {
    const FEATURE_ID: &'static str = "contacts";
    const CHILD_SUBKEYS: u16 = CONTACTS_EXPECTED_SUBKEYS;

    fn child_pointer(pointers: &SyncPointers) -> Option<&crate::models::sync::ChildPointer> {
        pointers.contacts.as_ref()
    }

    fn set_child_pointer(pointers: &mut SyncPointers, cp: crate::models::sync::ChildPointer) {
        pointers.contacts = Some(cp);
    }
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(ContactList {
    table: "oo_chat_contacts",
    cols: 1,
    col: 0,
    subkey: CONTACTS_SUBKEY,
    domain: CompressionDomain::Chat,
    op_type: OpType::ChatContacts,
    pack: pack_contact_list,
    unpack: unpack_contact_list,
});

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_contact_list(list: &ContactList) -> Result<Vec<u8>> {
    pack::<chat_capnp::ChatContactList>(|mut root| {
        root.last_updated().set(list.last_updated);
        #[allow(clippy::cast_possible_truncation)]
        let len = list.contacts.len() as u32;
        let mut contacts = root.contacts().init(len);
        for (i, contact) in list.contacts.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = contacts.at(idx).get();
            entry.id().set_str(&contact.id);
            entry.username().set_str(&contact.username);
            entry.dht_key().set_str(&contact.dht_key);
            entry.display_name().set_str(&contact.display_name);
            entry
                .conversation_record_key()
                .set_str(&contact.conversation_record_key);
            entry.status().set(contact.status.into());
            entry.added_at().set(contact.added_at);
        }
    })
}

fn unpack_contact_list(bytes: &[u8]) -> Result<ContactList> {
    unpack::<chat_capnp::ChatContactList, _>(bytes, |root| {
        let contacts_capnp = root.contacts().get();
        let mut contacts = Vec::with_capacity(contacts_capnp.len() as usize);
        for i in 0..contacts_capnp.len() {
            let c = contacts_capnp.at(i);
            contacts.push(ChatContact {
                id: c.id().get().as_str()?.to_string(),
                username: c.username().get().as_str()?.to_string(),
                dht_key: c.dht_key().get().as_str()?.to_string(),
                display_name: c.display_name().get().as_str()?.to_string(),
                conversation_record_key: c.conversation_record_key().get().as_str()?.to_string(),
                status: c.status()?.into(),
                added_at: c.added_at(),
            });
        }
        Ok(ContactList {
            contacts,
            last_updated: root.last_updated(),
        })
    })
}
