//! Chat contact models and DHT sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_millis,
        automerge::{from_automerge, reconcile_to_automerge},
        capnp::{pack, unpack},
    },
    models::generated::chat_capnp,
    veilid::{sync_manager, table_store},
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// Subkey within contacts child record for the contact list.
pub const CONTACTS_SUBKEY: u32 = 0;

/// Expected subkeys for the contacts child DHT record.
pub const CONTACTS_EXPECTED_SUBKEYS: u16 = 1;

/// Contact status in the chat system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactStatus {
    Pending,
    Active,
    Blocked,
}

impl ContactStatus {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Blocked => "blocked",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "active" => Self::Active,
            "blocked" => Self::Blocked,
            "pending" | _ => Self::Pending,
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
    pub status: String,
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
            status: ContactStatus::Pending.as_str().to_string(),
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

    pub fn remove_contact(&mut self, id: &str) -> bool {
        let initial_len = self.contacts.len();
        self.contacts.retain(|c| c.id != id);
        let removed = self.contacts.len() < initial_len;
        if removed {
            self.last_updated = now_epoch_millis();
        }
        removed
    }

    pub fn find_by_username(&self, username: &str) -> Option<&ChatContact> {
        self.contacts.iter().find(|c| c.username == username)
    }

    pub fn merge(&mut self, remote: &Self) -> bool {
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
            self.contacts.sort_by(|a, b| a.display_name.cmp(&b.display_name));
            self.last_updated = now_epoch_millis();
        }
        changed
    }
}

// ── Local storage (Table Store) ────────────────────────────────────────────

const CONTACTS_TABLE: &str = "oo_chat_contacts";
const CONTACTS_TABLE_COLS: u32 = 1;
const CONTACTS_COL: u32 = 0;

impl ContactList {
    pub async fn load(username: &str) -> Result<Self> {
        let Some(bytes) = table_store::load_opt(
            CONTACTS_TABLE,
            CONTACTS_TABLE_COLS,
            CONTACTS_COL,
            username.as_bytes(),
        )
        .await?
        else {
            return Ok(Self::default());
        };
        unpack_contact_list(&bytes)
    }

    pub async fn save(&self, username: &str) -> Result<()> {
        let buf = pack_contact_list(self)?;
        table_store::store(
            CONTACTS_TABLE,
            CONTACTS_TABLE_COLS,
            CONTACTS_COL,
            username.as_bytes(),
            &buf,
        )
        .await
    }
}

// ── DHT Sync (CRDT-based) ───────────────────────────────────────────────

impl ContactList {
    pub async fn sync_to_dht(
        &self,
        contacts_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing =
            sync_manager::read_subkey(contacts_key.clone(), CONTACTS_SUBKEY, secret)
                .await
                .ok();
        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(contacts_key, Some(keypair), CONTACTS_SUBKEY, &bytes, secret)
            .await
    }

    pub async fn load_from_dht(
        contacts_key: RecordKey,
        secret: &SharedSecret,
    ) -> Result<Self> {
        let bytes = sync_manager::read_subkey(contacts_key, CONTACTS_SUBKEY, secret).await?;
        from_automerge(&bytes)
    }
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

pub fn pack_contact_list(list: &ContactList) -> Result<Vec<u8>> {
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
            entry.conversation_record_key()
                .set_str(&contact.conversation_record_key);
            entry.status().set(match contact.status.as_str() {
                "active" => chat_capnp::ContactStatus::Active,
                "blocked" => chat_capnp::ContactStatus::Blocked,
                _ => chat_capnp::ContactStatus::Pending,
            });
            entry.added_at().set(contact.added_at);
        }
    })
}

pub fn unpack_contact_list(bytes: &[u8]) -> Result<ContactList> {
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
status: match c.status()? {
	chat_capnp::ContactStatus::Active => "active".to_string(),
	chat_capnp::ContactStatus::Blocked => "blocked".to_string(),
	_ => "pending".to_string(),
},
                added_at: c.added_at(),
            });
        }
        Ok(ContactList {
            contacts,
            last_updated: root.last_updated(),
        })
    })
}
