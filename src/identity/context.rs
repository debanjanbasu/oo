//! Identity sync context — DHT operations for identity DFLT records.

use std::{any, str::FromStr};

use anyhow::{anyhow, Context, Result};
use dioxus::logger::tracing::warn;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    compression::codec::CompressionDomain,
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        sync::store_trait::{DhtSyncableChild, DhtSubkey},
    },
    identity::models::SyncPointers,
    models::user::{self, User},
    veilid::{dict_sync, store, sync_manager},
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
        let user = user::load_user(username)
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

        let session = user::get_session_crypto(username);
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.runtime.keypair.clone())
            .context("No keypair available")?;

        let secret = if let Some(ctx) = session {
            ctx.dht_secret.clone()
        } else {
            user::dht_secret_for_username(username)
                .await
                .context("No DHT secret available")?
        };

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
        super::record::sync_subkey::<T>(self.key.clone(), &self.keypair, &self.user, &self.secret).await
    }

    /// Sync profile AND security in parallel.
    pub(crate) async fn sync_profile_and_security(&self) -> Result<()> {
        super::record::sync_profile_and_security(self.key.clone(), &self.keypair, &self.user, &self.secret).await
    }

    /// Resolve child record key, load local data, sync to child DHT record.
    pub(crate) async fn sync_child<T: DhtSyncableChild>(&self) -> Result<()> {
        let child_key = super::record::resolve_child_key_for::<T>(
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
            warn!("Stale child record for {}, clearing pointer and persisting", any::type_name::<T>());
            if let Some(user) = crate::USER.write().as_mut()
                && let Some(ref mut ptrs) = user.runtime.sync_pointers
            {
                ptrs.remove_feature_record(T::FEATURE_ID);
            }
            if let Ok(Some(mut persisted_user)) = crate::models::user::load_user(self.user.username()).await {
                if let Some(ref mut ptrs) = persisted_user.runtime.sync_pointers {
                    ptrs.remove_feature_record(T::FEATURE_ID);
                }
                if let Ok(bytes) = persisted_user.to_packed_capnp()
                    && let Err(persist_err) = crate::models::user::store::store_user_bytes(self.user.username(), &bytes).await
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
                let existing = store::load_opt(
                    &key,
                    4,
                    &secret,
                    true,
                    CompressionDomain::Structured,
                )
                .await?;
                let bytes = reconcile_to_automerge(existing.as_deref(), &pointers)?;
                store::store(&key, 4, &bytes, &secret).await
            }
        })
        .await
    }

    /// Write encrypted keypair blob to DHT subkey 3.
    pub(crate) async fn write_keypair(&self) -> Result<()> {
        super::record::write_keypair_blob(&self.key, &self.user).await
    }

    /// Publish trained dictionaries to DHT.
    pub(crate) async fn publish_dicts(&self) -> Result<()> {
        dict_sync::publish_to_dht(self.key.clone(), self.keypair.clone(), &self.secret).await
    }
}
