//! Identity sync context and standalone conversation sync functions.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use dioxus::logger::tracing::warn;

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        encryption::unwrap_conversation_key,
        sync::store_trait::{DhtSyncableChild, DhtSubkey},
    },
    models::{
        chat::manifest,
        pending_operation::PendingOperation,
        sync::SyncPointers,
        user::User,
    },
    user::{dht_secret_for_username, get_session_crypto, load_user},
};

use crate::{
    compression::codec::CompressionDomain,
    veilid::{dht_store, dht_sync, dict_sync, sync_manager},
};

/// Bundles identity-specific DHT state: record key, writer keypair,
/// password-derived secret, and the loaded user. Used for identity DFLT
/// record operations (profile, security, pointers, child records).
#[derive(Clone)]
pub struct IdentityContext {
    pub user: User,
    pub key: RecordKey,
    pub keypair: KeyPair,
    pub secret: SharedSecret,
}

impl IdentityContext {
    /// Resolve context from a stored user record.
    pub async fn for_user(username: &str) -> Result<Self> {
        let mut user = load_user(username)
            .await?
            .ok_or_else(|| anyhow!("User not found: {username}"))?;

        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = RecordKey::from_str(user.dht_key())
            .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        let key_len = key.ref_value().ref_key().len();
        if key_len != 32 {
            return Err(anyhow!(
                "DHT key has invalid length {key_len} (expected 32) — likely corrupted"
            ));
        }

        let session = get_session_crypto(username);
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.keypair.clone())
            .context("No keypair available")?;

        let secret = if let Some(ctx) = session {
            ctx.dht_secret.clone()
        } else {
            dht_secret_for_username(username)
                .await
                .context("No DHT secret available")?
        };

        user.keypair = Some(keypair.clone());

        Ok(Self { user, key, keypair, secret })
    }

    /// Username as bytes — the standard local `TableDB` key.
    pub fn key_bytes(&self) -> &[u8] {
        self.user.username().as_bytes()
    }

    // ── Identity sync methods ─────────────────────────────────────────

    /// Sync a `DhtSubkey` type (Profile, Security, `AppState`) to DHT.
    pub(crate) async fn sync_subkey<T: DhtSubkey + for<'a> From<&'a User>>(
        &self,
    ) -> Result<()> {
        dht_sync::sync_subkey::<T>(self.key.clone(), &self.user, &self.secret).await
    }

    /// Sync profile AND security in parallel.
    pub(crate) async fn sync_profile_and_security(&self) -> Result<()> {
        dht_sync::sync_profile_and_security(self.key.clone(), &self.user, &self.secret).await
    }

    /// Resolve child record key, load local data, sync to child DHT record.
    pub(crate) async fn sync_child<T: DhtSyncableChild>(&self) -> Result<()> {
        let child_key = dht_sync::resolve_child_key_for::<T>(
            self.key.clone(),
            &self.secret,
            &self.keypair,
        )
        .await
        .context("resolve_child_key_for failed")?;

        let result = T::load_local(self.key_bytes())
            .await?
            .sync_to_dht(child_key, self.keypair.clone(), &self.secret)
            .await;

        if let Err(ref e) = result
            && format!("{e:?}").contains("schema validation")
        {
            warn!("Stale child record for {}, clearing pointer and persisting", std::any::type_name::<T>());
            if let Some(user) = crate::USER.write().as_mut()
                && let Some(ref mut ptrs) = user.sync_pointers
            {
                ptrs.remove_feature_record(T::FEATURE_ID);
            }
            if let Ok(Some(mut persisted_user)) = crate::user::load_user(self.user.username()).await {
                if let Some(ref mut ptrs) = persisted_user.sync_pointers {
                    ptrs.remove_feature_record(T::FEATURE_ID);
                }
                if let Ok(bytes) = persisted_user.to_packed_capnp()
                    && let Err(persist_err) = crate::user::store::store_user_bytes(self.user.username(), &bytes).await
                {
                    warn!("Failed to persist cleared pointer: {persist_err}");
                }
            }
        }

        result.context("sync_to_dht failed")
    }

    /// Sync `SyncPointers` to DHT subkey 4.
    pub(crate) async fn sync_pointers(&self, payload: &[u8]) -> Result<()> {
        let pointers = from_automerge::<SyncPointers>(payload)?;
        let secret = self.secret.clone();
        sync_manager::with_record(self.key.clone(), Some(self.keypair.clone()), |key| {
            async move {
                let existing = dht_store::load_opt(
                    &key,
                    4,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?;
                let bytes = reconcile_to_automerge(existing.as_deref(), &pointers)?;
                dht_store::store(&key, 4, &bytes, &secret).await
            }
        })
        .await
    }

    /// Write encrypted keypair blob to DHT subkey 3.
    pub(crate) async fn write_keypair(&self) -> Result<()> {
        dht_sync::write_keypair_blob(&self.key, &self.user).await
    }

    /// Publish trained dictionaries to DHT.
    pub(crate) async fn publish_dicts(&self) -> Result<()> {
        dict_sync::publish_to_dht(self.key.clone(), self.keypair.clone(), &self.secret).await
    }
}

// ── Standalone conversation sync functions ────────────────────────────────

/// Resolves the conversation key from local storage, with key ring recovery.
async fn conversation_secret(
    target: &str,
    identity_key: &str,
    keypair: &KeyPair,
    fallback_secret: &SharedSecret,
) -> Result<SharedSecret> {
    let conv = crate::models::chat::local_store::load(target).await?;
    if conv.conv_key_bytes != [0u8; 32] {
        return Ok(conv.conv_secret());
    }
    if let Some(entry) = conv.key_ring.find_entry(identity_key)
        && let Ok(conv_key) = unwrap_conversation_key(&entry.wrapped_key, keypair, &conv.manifest.owner_identity_key).await
    {
        let mut updated = conv;
        updated.set_conv_key(&conv_key);
        if let Err(e) = crate::models::chat::local_store::save(target, &updated).await {
            warn!("Failed to re-cache conversation key: {e}");
        }
        return Ok(conv_key);
    }
    Ok(fallback_secret.clone())
}

/// Sync feed meta + head page to the conversation SMPL record.
pub async fn sync_conv_feed(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvFeedSync op missing target_key")?;

    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid conv target_key: {e}"))?;
    let conv = crate::models::chat::local_store::load(target).await?;
    let secret = if conv.conv_key_bytes == [0u8; 32] {
        conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?
    } else {
        conv.conv_secret()
    };
    let my_key = ctx.user.dht_key();
    let member_index = conv
        .roster
        .members
        .iter()
        .position(|m| m.identity_key == my_key)
        .context("Not in roster")?;

    let feed_subkey = crate::veilid::dht_sync::member_feed_subkey(member_index);
    let page_subkey = crate::veilid::dht_sync::member_page_subkey(member_index);

    let meta_bytes = reconcile_to_automerge(None, &conv.my_feed_meta)?;
    let page = conv.as_message_page();
    let page_bytes = reconcile_to_automerge(None, &page)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        dht_store::store(&key, feed_subkey, &meta_bytes, &secret).await?;
        dht_store::store(&key, page_subkey, &page_bytes, &secret).await
    })
    .await
}

/// Sync manifest to the conversation DHT record.
pub async fn sync_conv_manifest(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvManifestSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid manifest target_key: {e}"))?;
    let secret = conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?;

    let conv = crate::models::chat::local_store::load(target).await?;
    let manifest_bytes = reconcile_to_automerge(None, &conv.manifest)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        dht_store::store(&key, manifest::SUBKEY_MANIFEST, &manifest_bytes, &secret).await
    })
    .await
}

/// Sync roster to the conversation DHT record.
pub async fn sync_conv_roster(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvRosterSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid roster target_key: {e}"))?;
    let secret = conversation_secret(target, ctx.user.dht_key(), &ctx.keypair, &ctx.secret).await?;

    let conv = crate::models::chat::local_store::load(target).await?;
    let roster_bytes = reconcile_to_automerge(None, &conv.roster)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        dht_store::store(&key, manifest::SUBKEY_ROSTER, &roster_bytes, &secret).await
    })
    .await
}

/// Sync key ring to the conversation DHT record (subkey 2, unencrypted).
pub async fn sync_conv_key_ring(op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    let target = op
        .target_key
        .as_deref()
        .context("ConvKeyRingSync op missing target_key")?;
    let record_key =
        RecordKey::from_str(target).map_err(|e| anyhow!("Invalid key ring target_key: {e}"))?;

    let conv = crate::models::chat::local_store::load(target).await?;
    let key_ring_bytes = reconcile_to_automerge(None, &conv.key_ring)?;

    sync_manager::with_record(record_key, Some(ctx.keypair.clone()), |key| async move {
        dht_store::store_unencrypted(&key, manifest::SUBKEY_KEY_RING, &key_ring_bytes).await
    })
    .await
}
