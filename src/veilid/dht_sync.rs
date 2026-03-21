//! Identity-specific DHT sync operations.
//!
//! Manages automerge documents for CRDT-based conflict-free merging across
//! devices. Each identity record uses DFLT(16) with subkeys:
//! 0 – Profile (username, DOB, terms)
//! 1 – Security (PIN hash, biometrics flag)
//! 2 – App state (nav order)
//! 3 – Encrypted keypair blob (already password-encrypted, stored raw)
//! 4 – Pointers to child DHT records (TOTP, future features)
//! 5–15 – Reserved for future inline data

use std::str::FromStr;

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        encryption::{app_pepper, crypto_system},
    },
    models::{
        app_state::AppState,
        chat::{
            contact::CONTACTS_EXPECTED_SUBKEYS,
            conversation::{
                CONVERSATION_SUBKEY_COUNT, ConversationMeta, GroupMembership,
                SUBKEY_CONVERSATION_META, SUBKEY_GROUP_MEMBERSHIP,
            },
            message::{
                CONVERSATION_EXPECTED_SUBKEYS, ChatMessageList, SUBKEY_LOCAL_MESSAGES,
                SUBKEY_REMOTE_POINTER,
            },
        },
        sync::{ChildPointer, SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
        totp::TOTP_EXPECTED_SUBKEYS,
        user::User,
    },
    veilid::{dht_store, sync_manager, table_store},
};
use anyhow::{Context, Result};
use autosurgeon::Hydrate;
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

const SUBKEY_PROFILE: u32 = 0;
const SUBKEY_SECURITY: u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR: u32 = 3;
const SUBKEY_POINTERS: u32 = 4;

const IDENTITY_SUBKEY_COUNT: u16 = 16;

/// Creates a new DFLT(16) identity DHT record, a TOTP child record,
/// and writes all initial data including the pointers subkey.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let schema = DHTSchema::dflt(IDENTITY_SUBKEY_COUNT)?;
    let (key, _owner) = dht_store::create_record(schema).await?;

    // Create the TOTP child record eagerly
    let totp_schema = DHTSchema::dflt(1)?;
    let (totp_key, _totp_owner) = dht_store::create_record(totp_schema).await?;
    dht_store::close_record(totp_key.clone()).await?;

    let pointers = SyncPointers {
        totp: Some(ChildPointer {
            key: totp_key.to_string(),
            subkey_count: 1,
        }),
        contacts: None,
        conversations: None,
        dict_version: 1,
    };

    // Write all subkeys in parallel (including pointers)
    tokio::try_join!(
        write_profile_initial(key.clone(), user, password_secret),
        write_security_initial(key.clone(), user, password_secret),
        write_app_state_initial(key.clone(), app_state, password_secret),
        write_keypair_blob(key.clone(), user),
        write_pointers_initial(key.clone(), &pointers, password_secret),
    )?;

    dht_store::close_record(key.clone()).await?;
    Ok(key)
}

/// Optimized profile write for initial creation (skips DHT read).
async fn write_profile_initial(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let bytes = reconcile_to_automerge(None, &SyncProfile::from(user))?;
    dht_store::store(key, SUBKEY_PROFILE, &bytes, secret).await
}

/// Optimized security write for initial creation (skips DHT read).
async fn write_security_initial(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let bytes = reconcile_to_automerge(None, &SyncSecurity::from(user))?;
    dht_store::store(key, SUBKEY_SECURITY, &bytes, secret).await
}

/// Optimized app state write for initial creation (skips DHT read).
async fn write_app_state_initial(
    key: RecordKey,
    app_state: &AppState,
    secret: &SharedSecret,
) -> Result<()> {
    let sync_state = SyncAppState {
        nav_order: app_state
            .nav_bar_items
            .iter()
            .map(|item| item.label.to_string())
            .collect(),
    };
    // Skip loading existing data - we know it doesn't exist for initial creation
    let bytes = reconcile_to_automerge(None, &sync_state)?;
    dht_store::store(key, SUBKEY_APP_STATE, &bytes, secret).await
}

/// Optimized pointers write for initial creation (skips DHT read).
async fn write_pointers_initial(
    key: RecordKey,
    pointers: &SyncPointers,
    secret: &SharedSecret,
) -> Result<()> {
    let bytes = reconcile_to_automerge(None, pointers)?;
    dht_store::store(key, SUBKEY_POINTERS, &bytes, secret).await
}

/// Pulls identity from DHT and returns merged sync data including pointers.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState, SyncPointers)> {
    sync_manager::with_record(dht_key, None, |key| async move {
        let (profile, security, app_state, pointers) = tokio::try_join!(
            read_sync_data::<SyncProfile>(key.clone(), SUBKEY_PROFILE, password_secret),
            read_sync_data::<SyncSecurity>(key.clone(), SUBKEY_SECURITY, password_secret),
            read_sync_data::<SyncAppState>(key.clone(), SUBKEY_APP_STATE, password_secret),
            read_sync_data::<SyncPointers>(key, SUBKEY_POINTERS, password_secret),
        )?;
        Ok((profile, security, app_state, pointers))
    })
    .await
}

/// Syncs only the profile subkey to DHT with proper record management.
pub async fn sync_profile(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        write_profile(key, user, password_secret).await
    })
    .await
}

/// Syncs only the security subkey to DHT with proper record management.
pub async fn sync_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        write_security(key, user, password_secret).await
    })
    .await
}

/// Syncs the pointers subkey to DHT with proper record management.
pub async fn sync_pointers_to_dht(
    dht_key: RecordKey,
    pointers: &SyncPointers,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
) -> Result<()> {
    sync_manager::with_record(dht_key, keypair, |key| async move {
        let existing = dht_store::load_opt(key.clone(), SUBKEY_POINTERS, secret, false).await?;
        let bytes = reconcile_to_automerge(existing.as_deref(), pointers)?;
        dht_store::store(key, SUBKEY_POINTERS, &bytes, secret).await
    })
    .await
}

/// Reads the pointers subkey from the identity record.
pub async fn read_pointers(dht_key: RecordKey, secret: &SharedSecret) -> Result<SyncPointers> {
    sync_manager::read_subkey(dht_key, SUBKEY_POINTERS, secret)
        .await
        .and_then(|bytes| from_automerge(&bytes))
}

/// Derives a `SharedSecret` from a password hash for DHT encryption.
pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    crypto_system!(crypto);
    let pepper = app_pepper()?;
    Ok(crypto.derive_shared_secret(password_hash, pepper)?)
}

// ── Child record management ─────────────────────────────────────────

/// Resolves the TOTP child record key, creating or migrating as needed.
///
/// Reads the pointers subkey, ensures the TOTP child record exists with the
/// expected schema size, and writes back updated pointers if migration occurred.
/// Returns the resolved child record key.
pub async fn resolve_totp_child_key(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    let pointers = read_pointers(dht_key.clone(), secret).await?;
    let (totp_key, new_cp, migrated) = ensure_child_record(
        pointers.totp.as_ref(),
        TOTP_EXPECTED_SUBKEYS,
        secret,
        keypair,
    )
    .await?;

    if migrated {
        let updated = SyncPointers {
            totp: Some(new_cp),
            contacts: pointers.contacts,
            conversations: pointers.conversations,
            dict_version: pointers.dict_version,
        };
        sync_pointers_to_dht(dht_key, &updated, Some(keypair.clone()), secret).await?;
    }

    Ok(totp_key)
}

/// Creates, or migrates if needed, a child DHT record.
///
/// Returns `(record_key, pointer, was_changed)`. If `was_changed` is true,
/// the caller must write the updated pointer back to the identity record.
///
/// Three cases:
/// 1. `None` → create fresh `DFLT(expected_count)`, return `true`
/// 2. `Some` with matching count → return `false`
/// 3. `Some` with smaller count → create new record, copy subkeys, return `true`
pub async fn ensure_child_record(
    pointer: Option<&ChildPointer>,
    expected_count: u16,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<(RecordKey, ChildPointer, bool)> {
    match pointer {
        None => {
            // Case 1: No record yet — create fresh
            let schema = DHTSchema::dflt(expected_count)?;
            let (key, _owner) = dht_store::create_record(schema).await?;
            dht_store::close_record(key.clone()).await?;
            let cp = ChildPointer {
                key: key.to_string(),
                subkey_count: expected_count,
            };
            Ok((key, cp, true))
        }
        Some(cp) if cp.subkey_count >= expected_count => {
            // Case 2: Record exists with sufficient subkeys
            let key = RecordKey::from_str(&cp.key)
                .map_err(|e| anyhow::anyhow!("invalid child record key: {e}"))?;
            Ok((key, cp.clone(), false))
        }
        Some(cp) => {
            // Case 3: Record exists but needs more subkeys — migrate
            let old_key = RecordKey::from_str(&cp.key)
                .map_err(|e| anyhow::anyhow!("invalid child record key: {e}"))?;

            // Create new record with the expected count
            let schema = DHTSchema::dflt(expected_count)?;
            let (new_key, _owner) = dht_store::create_record(schema).await?;
            let new_key_copy = new_key.clone();

            // Copy all existing subkeys from old → new
            sync_manager::with_record(old_key, Some(keypair.clone()), |old_k| async move {
                for subkey in 0..u32::from(cp.subkey_count) {
                    let data = dht_store::load_opt(old_k.clone(), subkey, secret, true).await?;
                    if let Some(bytes) = data {
                        dht_store::store(new_key.clone(), subkey, &bytes, secret).await?;
                    }
                }
                Ok(())
            })
            .await?;

            dht_store::close_record(new_key_copy.clone()).await?;

            let new_cp = ChildPointer {
                key: new_key_copy.to_string(),
                subkey_count: expected_count,
            };
            Ok((new_key_copy, new_cp, true))
        }
    }
}

// ── Internal helpers ─────────────────────────────────────────────────

async fn read_sync_data<T: Hydrate>(
    key: RecordKey,
    subkey: u32,
    secret: &SharedSecret,
) -> Result<T> {
    let bytes = sync_manager::read_subkey(key, subkey, secret).await?;
    from_automerge(&bytes)
}

async fn write_profile(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let existing = dht_store::load_opt(key.clone(), SUBKEY_PROFILE, secret, false).await?;
    let bytes = reconcile_to_automerge(existing.as_deref(), &SyncProfile::from(user))?;
    dht_store::store(key, SUBKEY_PROFILE, &bytes, secret).await
}

async fn write_security(key: RecordKey, user: &User, secret: &SharedSecret) -> Result<()> {
    let existing = dht_store::load_opt(key.clone(), SUBKEY_SECURITY, secret, false).await?;
    let bytes = reconcile_to_automerge(existing.as_deref(), &SyncSecurity::from(user))?;
    dht_store::store(key, SUBKEY_SECURITY, &bytes, secret).await
}

async fn write_keypair_blob(key: RecordKey, user: &User) -> Result<()> {
    let nonce_len = u32::try_from(user.nonce().len()).context("nonce length overflow")?;
    let mut blob = Vec::with_capacity(4 + user.nonce().len() + user.keypair_encrypted().len());
    blob.extend_from_slice(&nonce_len.to_le_bytes());
    blob.extend_from_slice(user.nonce());
    blob.extend_from_slice(user.keypair_encrypted());
    dht_store::store_unencrypted(key, SUBKEY_KEYPAIR, &blob).await
}

// ── Username directory ───────────────────────────────────────────────

const DIR_TABLE: &str = "oo_directory";
const DIR_TABLE_COLS: u32 = 1;

/// Creates a DFLT(1) directory record mapping username to the identity DHT key.
pub async fn create_directory_entry(username: &str, identity_key: &RecordKey) -> Result<()> {
    let schema = DHTSchema::dflt(1)?;
    let (dir_key, _owner) = dht_store::create_record(schema).await?;

    let value = identity_key.to_string().into_bytes();
    dht_store::store_unencrypted(dir_key.clone(), 0, &value).await?;
    dht_store::close_record(dir_key.clone()).await?;

    table_store::store(
        DIR_TABLE,
        DIR_TABLE_COLS,
        0,
        username.as_bytes(),
        dir_key.to_string().as_bytes(),
    )
    .await?;
    Ok(())
}

// ── Chat child record management ───────────────────────────────────────

/// Resolves the contacts child record key, creating or migrating as needed.
pub async fn resolve_contacts_child_key(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    let pointers = read_pointers(dht_key.clone(), secret).await?;
    let (contacts_key, new_cp, migrated) = ensure_child_record(
        pointers.contacts.as_ref(),
        CONTACTS_EXPECTED_SUBKEYS,
        secret,
        keypair,
    )
    .await?;

    if migrated {
        let updated = SyncPointers {
            totp: pointers.totp,
            contacts: Some(new_cp),
            conversations: pointers.conversations,
            dict_version: pointers.dict_version,
        };
        sync_pointers_to_dht(dht_key, &updated, Some(keypair.clone()), secret).await?;
    }

    Ok(contacts_key)
}

/// Resolves the conversations index child record key, creating or migrating as needed.
pub async fn resolve_conversations_child_key(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    let pointers = read_pointers(dht_key.clone(), secret).await?;
    let (conv_key, new_cp, migrated) = ensure_child_record(
        pointers.conversations.as_ref(),
        CONVERSATION_SUBKEY_COUNT,
        secret,
        keypair,
    )
    .await?;

    if migrated {
        let updated = SyncPointers {
            totp: pointers.totp,
            contacts: pointers.contacts,
            conversations: Some(new_cp),
            dict_version: pointers.dict_version,
        };
        sync_pointers_to_dht(dht_key, &updated, Some(keypair.clone()), secret).await?;
    }

    Ok(conv_key)
}

/// Creates a new DFLT(4) conversation record for a direct chat.
/// Returns the record key.
pub async fn create_conversation_record(
    other_username: &str,
    _current_username: &str,
    secret: &SharedSecret,
) -> Result<(RecordKey, KeyPair)> {
    let schema = DHTSchema::dflt(CONVERSATION_EXPECTED_SUBKEYS)?;
    let (key, owner) = dht_store::create_record(schema).await?;

    // Write conversation metadata
    let meta = ConversationMeta::new_direct(other_username);
    let meta_bytes = reconcile_to_automerge(None, &meta)?;
    dht_store::store(key.clone(), SUBKEY_CONVERSATION_META, &meta_bytes, secret).await?;

    // Write empty message list
    let empty_msgs = ChatMessageList::default();
    let msg_bytes = reconcile_to_automerge(None, &empty_msgs)?;
    dht_store::store(key.clone(), SUBKEY_LOCAL_MESSAGES, &msg_bytes, secret).await?;

    dht_store::close_record(key.clone()).await?;

    Ok((key, owner))
}

/// Creates a new DFLT(4) conversation record for a group chat.
pub async fn create_group_conversation_record(
    title: &str,
    creator: &str,
    secret: &SharedSecret,
) -> Result<(RecordKey, KeyPair)> {
    let schema = DHTSchema::dflt(CONVERSATION_EXPECTED_SUBKEYS)?;
    let (key, owner) = dht_store::create_record(schema).await?;

    // Write conversation metadata
    let meta = ConversationMeta::new_group(title, creator);
    let meta_bytes = reconcile_to_automerge(None, &meta)?;
    dht_store::store(key.clone(), SUBKEY_CONVERSATION_META, &meta_bytes, secret).await?;

    // Write empty message list
    let empty_msgs = ChatMessageList::default();
    let msg_bytes = reconcile_to_automerge(None, &empty_msgs)?;
    dht_store::store(key.clone(), SUBKEY_LOCAL_MESSAGES, &msg_bytes, secret).await?;

    // Write group membership
    let membership = GroupMembership::new(title, creator);
    let mem_bytes = reconcile_to_automerge(None, &membership)?;
    dht_store::store(key.clone(), SUBKEY_GROUP_MEMBERSHIP, &mem_bytes, secret).await?;

    dht_store::close_record(key.clone()).await?;

    Ok((key, owner))
}

/// Stores the remote conversation key pointer in subkey 2.
pub async fn set_remote_conversation_pointer(
    conversation_key: RecordKey,
    remote_conversation_key: &str,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
) -> Result<()> {
    sync_manager::with_record(conversation_key, keypair, |key| async move {
        let existing =
            dht_store::load_opt(key.clone(), SUBKEY_REMOTE_POINTER, secret, false).await?;
        let pointer_data = RemotePointer {
            key: remote_conversation_key.to_string(),
        };
        let bytes = reconcile_to_automerge(existing.as_deref(), &pointer_data)?;
        dht_store::store(key, SUBKEY_REMOTE_POINTER, &bytes, secret).await
    })
    .await
}

/// Reads the remote conversation key pointer from subkey 2.
pub async fn read_remote_conversation_pointer(
    conversation_key: RecordKey,
    secret: &SharedSecret,
) -> Result<Option<String>> {
    let Ok(bytes) =
        sync_manager::read_subkey(conversation_key, SUBKEY_REMOTE_POINTER, secret).await
    else {
        return Ok(None);
    };
    let pointer: RemotePointer = from_automerge(&bytes)?;
    Ok(Some(pointer.key))
}

/// Small struct for the remote pointer subkey.
#[derive(Debug, Clone, Default, PartialEq, Eq, autosurgeon::Reconcile, autosurgeon::Hydrate)]
struct RemotePointer {
    pub key: String,
}

/// Writes the remote conversation key pointer (used when receiving a contact acceptance).
pub async fn write_remote_pointer(
    conversation_key: RecordKey,
    remote_key: &str,
    secret: &SharedSecret,
) -> Result<()> {
    let existing = dht_store::load_opt(
        conversation_key.clone(),
        SUBKEY_REMOTE_POINTER,
        secret,
        false,
    )
    .await?;
    let pointer_data = RemotePointer {
        key: remote_key.to_string(),
    };
    let bytes = reconcile_to_automerge(existing.as_deref(), &pointer_data)?;
    dht_store::store(conversation_key, SUBKEY_REMOTE_POINTER, &bytes, secret).await
}

// ── Typing indicators ───────────────────────────────────────────────────

/// Updates the typing indicator in the conversation meta (subkey 0).
/// Call this when the local user starts typing.
pub async fn set_typing_indicator(
    conversation_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> Result<()> {
    sync_manager::with_record(conversation_key, Some(keypair), |key| async move {
        let existing =
            dht_store::load_opt(key.clone(), SUBKEY_CONVERSATION_META, secret, false).await?;
        let mut meta: ConversationMeta = match &existing {
            Some(bytes) => from_automerge(bytes)?,
            None => return Ok(()),
        };
        meta.set_typing();
        let bytes = reconcile_to_automerge(existing.as_deref(), &meta)?;
        dht_store::store(key, SUBKEY_CONVERSATION_META, &bytes, secret).await
    })
    .await
}

/// Clears the typing indicator when the user stops typing.
pub async fn clear_typing_indicator(
    conversation_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
) -> Result<()> {
    sync_manager::with_record(conversation_key, Some(keypair), |key| async move {
        let existing =
            dht_store::load_opt(key.clone(), SUBKEY_CONVERSATION_META, secret, false).await?;
        let mut meta: ConversationMeta = match &existing {
            Some(bytes) => from_automerge(bytes)?,
            None => return Ok(()),
        };
        meta.clear_typing();
        let bytes = reconcile_to_automerge(existing.as_deref(), &meta)?;
        dht_store::store(key, SUBKEY_CONVERSATION_META, &bytes, secret).await
    })
    .await
}

/// Marks messages as read up to a timestamp.
pub async fn mark_messages_read(
    conversation_key: RecordKey,
    keypair: KeyPair,
    secret: &SharedSecret,
    read_up_to: u64,
) -> Result<()> {
    sync_manager::with_record(conversation_key, Some(keypair), |key| async move {
        let existing =
            dht_store::load_opt(key.clone(), SUBKEY_CONVERSATION_META, secret, false).await?;
        let mut meta: ConversationMeta = match &existing {
            Some(bytes) => from_automerge(bytes)?,
            None => return Ok(()),
        };
        meta.mark_read(read_up_to);
        let bytes = reconcile_to_automerge(existing.as_deref(), &meta)?;
        dht_store::store(key, SUBKEY_CONVERSATION_META, &bytes, secret).await
    })
    .await
}
