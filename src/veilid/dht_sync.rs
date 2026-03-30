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

use std::{collections::HashMap, str::FromStr};

use crate::{
    helpers::{
        automerge::{reconcile_to_automerge, from_automerge},
        sync::store_trait::{DhtSubkey, DhtSyncableChild},
        encryption::{app_pepper, crypto_system},
    },
    models::{
        app_state::AppState,
        chat::{
            conversation::{ConversationMeta, SUBKEY_CONVERSATION_META},
            message::{ChatMessageList, SUBKEY_LOCAL_MESSAGES, SUBKEY_REMOTE_POINTER, CONVERSATION_EXPECTED_SUBKEYS},
        },
        sync::{ChildPointer, SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
        user::User,
    },
    veilid::{
        compression::CompressionDomain,
        dht_store,
        sync_manager,
        veilid_core::get_veilid_api,
    },
    USER,
};


use anyhow::{Context, Result};
use dioxus::{logger::tracing::debug, prelude::ReadableExt};
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

const SUBKEY_PROFILE: u32 = 0;
const SUBKEY_SECURITY: u32 = 1;
const SUBKEY_APP_STATE: u32 = 2;
const SUBKEY_KEYPAIR: u32 = 3;
const SUBKEY_POINTERS: u32 = 4;

/// Creates a mapping from username to identity key in the global directory.
pub async fn create_directory_entry(username: &str, key: &RecordKey) -> Result<()> {
    let api = get_veilid_api().await?;
    let table = api.table_store()?.open("oo_directory", 1).await?;
    table.store(0, username.as_bytes(), key.to_string().as_bytes()).await?;
    Ok(())
}

// ── Chat record management ───────────────────────────────────────────

/// Creates a new child DHT record for a direct conversation.
pub async fn create_conversation_record(
    other_username: &str,
    secret: &SharedSecret,
) -> Result<RecordKey> {
    let (key, _owner) = dht_store::create_record(DHTSchema::dflt(CONVERSATION_EXPECTED_SUBKEYS)?).await?;

    let meta = ConversationMeta::new_direct(other_username);
    let meta_bytes = reconcile_to_automerge(None, &meta)?;
    dht_store::store(&key, SUBKEY_CONVERSATION_META, &meta_bytes, secret, CompressionDomain::Chat).await?;

    let empty_msgs = ChatMessageList::default();
    let msg_bytes = reconcile_to_automerge(None, &empty_msgs)?;
    dht_store::store(&key, SUBKEY_LOCAL_MESSAGES, &msg_bytes, secret, CompressionDomain::Chat).await?;

    // Close the record — create_record leaves it open
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok(key)
}

/// Writes a pointer to a remote user's identity record into a conversation record.
pub async fn write_remote_pointer(
    conversation_key: RecordKey,
    remote_identity_key: String,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
) -> Result<()> {
    sync_manager::with_record(conversation_key, keypair, |key| async move {
        dht_store::store(
            &key,
            SUBKEY_REMOTE_POINTER,
            remote_identity_key.as_bytes(),
            secret,
            CompressionDomain::Chat,
        )
        .await
    })
    .await
}

/// Helper for CRDT reconciliation of conversation metadata.
async fn update_conversation_meta(
    key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
    transform: impl FnOnce(&mut ConversationMeta),
) -> Result<()> {
    sync_manager::with_record(key.clone(), keypair, |key| async move {
        let existing = dht_store::load_opt(
            &key, SUBKEY_CONVERSATION_META, secret, false, CompressionDomain::Chat,
        ).await?;
        let mut meta: ConversationMeta = match &existing {
            Some(bytes) => from_automerge(bytes)?,
            None => return Err(anyhow::anyhow!("Conversation meta not found")),
        };
        transform(&mut meta);
        let bytes = reconcile_to_automerge(existing.as_deref(), &meta)?;
        dht_store::store(&key, SUBKEY_CONVERSATION_META, &bytes, secret, CompressionDomain::Chat).await
    })
    .await
}

pub async fn set_typing_indicator(
    conversation_key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
) -> Result<()> {
    update_conversation_meta(conversation_key, keypair, secret, ConversationMeta::set_typing).await
}

pub async fn clear_typing_indicator(
    conversation_key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
) -> Result<()> {
    update_conversation_meta(conversation_key, keypair, secret, ConversationMeta::clear_typing).await
}

pub async fn mark_messages_read(
    conversation_key: RecordKey,
    keypair: Option<KeyPair>,
    secret: &SharedSecret,
    timestamp: u64,
) -> Result<()> {
    update_conversation_meta(conversation_key, keypair, secret, |meta| meta.mark_read(timestamp)).await
}

/// Creates the initial DFLT(16) identity record for a new user.
pub async fn create_identity_record(
    user: &User,
    app_state: &AppState,
    password_secret: &SharedSecret,
) -> Result<RecordKey> {
    let keypair = user.keypair.as_ref()
        .context("No keypair available for identity creation")?;
    let key = dht_store::create_record_with_keypair(DHTSchema::dflt(16)?, keypair.clone()).await?;

    let profile = SyncProfile::from(user);
    let security = SyncSecurity::from(user);
    let app_state = SyncAppState {
        nav_order: app_state.nav_bar_items.iter().map(|i| i.label.to_string()).collect(),
    };

    // Pre-create child record for TOTP (index 4 registry)
    let (totp_key, _totp_cp, _totp_mig) =
        ensure_child_record(None, TotpTokenList::CHILD_SUBKEYS)
            .await?;

    let mut pointers = SyncPointers {
        totp: Some(ChildPointer {
            key: totp_key.to_string(),
            subkey_count: TotpTokenList::CHILD_SUBKEYS,
        }),
        contacts: None,
        conversations: None,
        dict_version: 1,
        features: HashMap::new(),
    };
    pointers.set_feature_record(TotpTokenList::FEATURE_ID, &totp_key.to_string(), TotpTokenList::CHILD_SUBKEYS);

    tokio::try_join!(
        write_initial(&key, SUBKEY_PROFILE, &profile, password_secret, CompressionDomain::Structured),
        write_initial(&key, SUBKEY_SECURITY, &security, password_secret, CompressionDomain::Structured),
        write_initial(&key, SUBKEY_APP_STATE, &app_state, password_secret, CompressionDomain::Structured),
        write_keypair_blob(&key, user),
        write_initial(&key, SUBKEY_POINTERS, &pointers, password_secret, CompressionDomain::Structured),
    )?;

    // Close the record — create_record leaves it open
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok(key)
}

/// Resolves the child record key for any `DhtSyncableChild` type.
///
/// Creates or migrates the child record as needed, then returns its key.
pub async fn resolve_child_key_for<T: DhtSyncableChild>(
    dht_key: RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> Result<RecordKey> {
    // Try to get cached pointers if this is the current user
    let (cached_pointers, is_current_user) = {
        let guard = USER.read();
        guard.as_ref().map_or((None, false), |user| {
            if user.dht_key() == dht_key.to_string() {
                (user.sync_pointers.clone(), true)
            } else {
                (None, false)
            }
        })
    };

    let pointers = if let Some(p) = cached_pointers {
        p
    } else {
        let p = SyncPointers::read_from(dht_key.clone(), secret).await?;
        if is_current_user && let Some(user) = USER.write().as_mut()
            && user.sync_pointers.is_none()
        {
             user.set_sync_pointers(p.clone());
        }
        p
    };
    
    // Check registry first
    if let Some(record_key_str) = pointers.get_feature_record(T::FEATURE_ID)
        && let Ok(key) = RecordKey::from_str(record_key_str)
    {
        return Ok(key);
    }

    let (key, new_cp, migrated) = ensure_child_record(
        T::child_pointer(&pointers),
        T::CHILD_SUBKEYS,
    )
    .await?;

    if migrated {
        // Update local cache if we modified pointers
        let mut updated = pointers;
        let child_cp = ChildPointer {
            key: new_cp.key.clone(),
            subkey_count: new_cp.subkey_count,
        };
        updated.set_feature_record(T::FEATURE_ID, &new_cp.key, T::CHILD_SUBKEYS);
        T::set_child_pointer(&mut updated, new_cp);
        
        updated.write_to(dht_key, Some(keypair.clone()), secret).await?;

        if is_current_user {
            // Re-read USER to avoid overwriting concurrent updates (TOCTOU).
            // SyncPointers is additive — only merge our new child pointer.
            if let Some(user) = USER.write().as_mut() {
                let mut current = user.sync_pointers.clone().unwrap_or(updated);
                current.set_feature_record(T::FEATURE_ID, &child_cp.key, T::CHILD_SUBKEYS);
                T::set_child_pointer(&mut current, child_cp);
                user.set_sync_pointers(current);
            }
        }
    }

    Ok(key)
}

/// Creates, or migrates if needed, a child DHT record.
pub async fn ensure_child_record(
    pointer: Option<&ChildPointer>,
    expected_count: u16,
) -> Result<(RecordKey, ChildPointer, bool)> {
    if let Some(cp) = pointer {
        let key = RecordKey::from_str(&cp.key).context("invalid child record key in pointer")?;
        if cp.subkey_count == expected_count {
            return Ok((key, cp.clone(), false));
        }
        debug!("Migrating child record {} from {} to {} subkeys", cp.key, cp.subkey_count, expected_count);
    }

    let (key, _owner) = dht_store::create_record(DHTSchema::dflt(expected_count)?).await?;

    let cp = ChildPointer {
        key: key.to_string(),
        subkey_count: expected_count,
    };

    // Close the record — create_record leaves it open
    get_veilid_api().await?.routing_context()?.close_dht_record(key.clone()).await?;

    Ok((key, cp, true))
}

// ── Generic helpers ──────────────────────────────────────────────────

/// Write an automerge document to a subkey for the first time (no DHT read).
async fn write_initial<T: autosurgeon::Reconcile>(
    key: &RecordKey,
    subkey: u32,
    data: &T,
    secret: &SharedSecret,
    domain: CompressionDomain,
) -> Result<()> {
    let bytes = reconcile_to_automerge(None, data)?;
    dht_store::store(key, subkey, &bytes, secret, domain).await
}

/// Pulls identity from DHT and returns merged sync data including pointers.
pub async fn sync_from_dht(
    dht_key: RecordKey,
    password_secret: &SharedSecret,
) -> Result<(SyncProfile, SyncSecurity, SyncAppState, SyncPointers)> {
    sync_manager::with_record(dht_key, None, |key| async move {
        let (profile_bytes, security_bytes, app_state_bytes, pointers_bytes) = tokio::try_join!(
            async { dht_store::load_opt(&key, SUBKEY_PROFILE, password_secret, true, CompressionDomain::Structured).await },
            async { dht_store::load_opt(&key, SUBKEY_SECURITY, password_secret, true, CompressionDomain::Structured).await },
            async { dht_store::load_opt(&key, SUBKEY_APP_STATE, password_secret, true, CompressionDomain::Structured).await },
            async { dht_store::load_opt(&key, SUBKEY_POINTERS, password_secret, true, CompressionDomain::Structured).await },
        )?;
        let profile: SyncProfile = profile_bytes.as_deref().map_or_else(|| Ok(SyncProfile::default()), from_automerge)?;
        let security: SyncSecurity = security_bytes.as_deref().map_or_else(|| Ok(SyncSecurity::default()), from_automerge)?;
        let app_state: SyncAppState = app_state_bytes.as_deref().map_or_else(|| Ok(SyncAppState::default()), from_automerge)?;
        let pointers: SyncPointers = pointers_bytes.as_deref().map_or_else(|| Ok(SyncPointers::default()), from_automerge)?;
        Ok((profile, security, app_state, pointers))
    })
    .await
}

/// Syncs only the profile subkey to DHT with proper record management.
///
/// Inlines load+reconcile+store to avoid nested `with_record` (since
/// `DhtSubkey::write_to` calls `with_record` internally).
pub async fn sync_profile(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    let profile = SyncProfile::from(user);
    let secret = password_secret.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        let existing = dht_store::load_opt(
            &key, SyncProfile::SUBKEY, &secret, true, SyncProfile::DOMAIN,
        ).await.ok().flatten();
        let bytes = reconcile_to_automerge(existing.as_deref(), &profile)?;
        dht_store::store(&key, SyncProfile::SUBKEY, &bytes, &secret, SyncProfile::DOMAIN).await
    })
    .await
}

/// Syncs only the security subkey to DHT with proper record management.
///
/// Inlines load+reconcile+store to avoid nested `with_record` (since
/// `DhtSubkey::write_to` calls `with_record` internally).
pub async fn sync_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    let security = SyncSecurity::from(user);
    let secret = password_secret.clone();
    sync_manager::with_record(dht_key, keypair, |key| async move {
        let existing = dht_store::load_opt(
            &key, SyncSecurity::SUBKEY, &secret, true, SyncSecurity::DOMAIN,
        ).await.ok().flatten();
        let bytes = reconcile_to_automerge(existing.as_deref(), &security)?;
        dht_store::store(&key, SyncSecurity::SUBKEY, &bytes, &secret, SyncSecurity::DOMAIN).await
    })
    .await
}

/// Syncs both profile and security subkeys to DHT in parallel.
///
/// Uses `tokio::try_join!` to perform independent operations concurrently,
/// reducing latency when both subkeys need to be updated.
pub async fn sync_profile_and_security(
    dht_key: RecordKey,
    user: &User,
    password_secret: &SharedSecret,
) -> Result<()> {
    let keypair = user.keypair.clone();
    let profile = SyncProfile::from(user);
    let security = SyncSecurity::from(user);
    let secret = password_secret.clone();

    sync_manager::with_record(dht_key, keypair, |key| async move {
        tokio::try_join!(
            async {
                let existing = dht_store::load_opt(
                    &key, SUBKEY_PROFILE, &secret, false, CompressionDomain::Structured,
                ).await.ok().flatten();
                let merged = reconcile_to_automerge(existing.as_deref(), &profile)?;
                dht_store::store(&key, SUBKEY_PROFILE, &merged, &secret, CompressionDomain::Structured).await
            },
            async {
                let existing = dht_store::load_opt(
                    &key, SUBKEY_SECURITY, &secret, false, CompressionDomain::Structured,
                ).await.ok().flatten();
                let merged = reconcile_to_automerge(existing.as_deref(), &security)?;
                dht_store::store(&key, SUBKEY_SECURITY, &merged, &secret, CompressionDomain::Structured).await
            }
        )?;
        Ok(())
    }).await
}

/// Derives a `SharedSecret` from a password hash for DHT encryption.
pub async fn derive_dht_secret(password_hash: &[u8]) -> Result<SharedSecret> {
    crypto_system!(crypto);
    let pepper = app_pepper()?;
    Ok(crypto.derive_shared_secret(password_hash, pepper)?)
}

pub async fn write_keypair_blob(key: &RecordKey, user: &User) -> Result<()> {
    let nonce_len = u32::try_from(user.nonce().len()).context("nonce length overflow")?;
    let mut blob = Vec::with_capacity(4 + user.nonce().len() + user.keypair_encrypted().len());
    blob.extend_from_slice(&nonce_len.to_le_bytes());
    blob.extend_from_slice(user.nonce());
    blob.extend_from_slice(user.keypair_encrypted());
    dht_store::store_unencrypted(key, SUBKEY_KEYPAIR, &blob).await
}

/// Re-encrypts all AEAD-encrypted DHT subkeys after a password change.
///
/// Subkeys 0 (Profile), 1 (Security), 2 (App State), and 4 (Pointers) are
/// read with `old_secret`, decrypted, then re-encrypted with `new_secret`.
/// Subkey 3 (keypair blob) is handled separately via [`write_keypair_blob`].
pub async fn reencrypt_subkeys(
    dht_key: &RecordKey,
    old_secret: &SharedSecret,
    new_secret: &SharedSecret,
    user: &User,
) -> Result<()> {
    let old_secret = old_secret.clone();
    let new_secret = new_secret.clone();
    let user = user.clone();
    sync_manager::with_record(dht_key.clone(), user.keypair.clone(), |key| async move {
        let encrypted_subkeys: &[(u32, CompressionDomain)] = &[
            (SUBKEY_PROFILE, CompressionDomain::Structured),
            (SUBKEY_SECURITY, CompressionDomain::Structured),
            (SUBKEY_APP_STATE, CompressionDomain::Structured),
            (SUBKEY_POINTERS, CompressionDomain::Structured),
        ];

        for &(subkey, domain) in encrypted_subkeys {
            let Some(raw_bytes) = dht_store::load_opt(&key, subkey, &old_secret, true, domain).await?
            else {
                continue;
            };
            dht_store::store(&key, subkey, &raw_bytes, &new_secret, domain).await?;
        }

        write_keypair_blob(&key, &user).await?;

        Ok(())
    })
    .await
}
