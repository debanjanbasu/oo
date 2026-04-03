//! DHT context wrapper for passing record key, keypair, and secret together.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use veilid_core::{DHTSchema, KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        sync::store_trait::{DhtSyncableChild, DhtSubkey},
    },
    models::{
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

/// Bundles every value DHT operations need: record key, writer keypair,
/// encryption secret, and the loaded user. Constructed once per sync cycle
/// and threaded through all sub-operations.
#[derive(Clone)]
pub struct DhtContext {
    pub user: User,
    pub key: RecordKey,
    pub keypair: KeyPair,
    pub secret: SharedSecret,
}

impl DhtContext {
    /// Resolve context from a stored user record.
    ///
    /// Pre-populates `user.keypair` so callers don't need to manually set it.
    pub async fn for_user(username: &str) -> Result<Self> {
        let mut user = load_user(username)
            .await?
            .ok_or_else(|| anyhow!("User not found: {username}"))?;

        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = RecordKey::from_str(user.dht_key())
            .map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        // Defense-in-depth: Veilid's from_str accepts any base64 length;
        // validation only happens at open_dht_record. Catch short keys early.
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

    // ── Drain-loop methods (used by sync_queue only) ─────────────────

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
    ///
    /// On schema validation failure (stale record with wrong owner), clears
    /// the cached pointer so the next retry creates a fresh record.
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
            dioxus::logger::tracing::warn!("Stale child record for {}, clearing pointer and persisting", std::any::type_name::<T>());
            if let Some(user) = crate::USER.write().as_mut()
                && let Some(ref mut ptrs) = user.sync_pointers
            {
                ptrs.remove_feature_record(T::FEATURE_ID);
            }
            // Bug #23: persist cleared pointer so it survives restart
            if let Ok(Some(mut persisted_user)) = crate::user::load_user(self.user.username()).await {
                if let Some(ref mut ptrs) = persisted_user.sync_pointers {
                    ptrs.remove_feature_record(T::FEATURE_ID);
                }
                if let Ok(bytes) = persisted_user.to_packed_capnp()
                    && let Err(persist_err) = crate::user::store::store_user_bytes(self.user.username(), &bytes).await
                {
                    dioxus::logger::tracing::warn!("Failed to persist cleared pointer: {persist_err}");
                }
            }
        }

        result.context("sync_to_dht failed")
    }

    pub(crate) async fn sync_feed_messages(&self, op: &PendingOperation) -> Result<()> {
        let target = op
            .target_key
            .as_deref()
            .context("FeedMessages op missing target_key")?;

        let feed_key =
            RecordKey::from_str(target).map_err(|e| anyhow!("Invalid feed target_key: {e}"))?;

        let mut meta =
            crate::models::chat::feed::ParticipantFeedMeta::load_local_meta(target.as_bytes())
                .await?;
        let page =
            crate::models::chat::feed::MessagePage::load_local_page(target.as_bytes()).await?;
        let page_bytes = reconcile_to_automerge(None, &page)?;

        let page_key = if meta.head_page_key.is_empty() {
            let key = dht_store::create_record_with_keypair(
                DHTSchema::dflt(1)?,
                self.keypair.clone(),
            )
            .await?;
            meta.head_page_key = key.to_string();
            meta.save_local_meta(target.as_bytes()).await?;
            key
        } else {
            RecordKey::from_str(&meta.head_page_key)
                .map_err(|e| anyhow!("Invalid head_page_key: {e}"))?
        };

        let secret = self.secret.clone();
        sync_manager::with_record(page_key, Some(self.keypair.clone()), |key| async move {
            dht_store::store(
                &key,
                crate::models::chat::feed::SUBKEY_PAGE_DATA,
                &page_bytes,
                &secret,
                CompressionDomain::Chat,
            )
            .await
        })
        .await?;

        dht_sync::write_feed_meta(feed_key, Some(self.keypair.clone()), &self.secret, &meta).await
    }

    /// Sync manifest subkeys (manifest + roster) to the manifest DHT record.
    pub(crate) async fn sync_manifest(&self, op: &PendingOperation) -> Result<()> {
        let target = op
            .target_key
            .as_deref()
            .context("ManifestSync op missing target_key")?;
        let manifest_key =
            RecordKey::from_str(target).map_err(|e| anyhow!("Invalid manifest target_key: {e}"))?;

        // Sync manifest subkey
        let manifest = crate::models::chat::manifest::ConversationManifest::load_local_manifest(target.as_bytes()).await?;
        let manifest_bytes = crate::helpers::automerge::reconcile_to_automerge(None, &manifest)?;

        sync_manager::with_record(manifest_key, Some(self.keypair.clone()), |key| async move {
            dht_store::store(
                &key,
                crate::models::chat::manifest::SUBKEY_MANIFEST,
                &manifest_bytes,
                &self.secret,
                CompressionDomain::Chat,
            )
            .await
        })
        .await
    }

    /// Sync roster to the manifest DHT record.
    pub(crate) async fn sync_roster(&self, op: &PendingOperation) -> Result<()> {
        let target = op
            .target_key
            .as_deref()
            .context("RosterSync op missing target_key")?;
        let manifest_key =
            RecordKey::from_str(target).map_err(|e| anyhow!("Invalid roster target_key: {e}"))?;

        let roster = crate::models::chat::manifest::ConversationRoster::load_local_roster(target.as_bytes()).await?;
        let roster_bytes = crate::helpers::automerge::reconcile_to_automerge(None, &roster)?;

        sync_manager::with_record(manifest_key, Some(self.keypair.clone()), |key| async move {
            dht_store::store(
                &key,
                crate::models::chat::manifest::SUBKEY_ROSTER,
                &roster_bytes,
                &self.secret,
                CompressionDomain::Chat,
            )
            .await
        })
        .await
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
                dht_store::store(&key, 4, &bytes, &secret, CompressionDomain::Structured).await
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
