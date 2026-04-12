//! Identity sync context — DHT operations for identity DFLT records.

use anyhow::{Context, Result, anyhow};
use dioxus::logger::tracing::warn;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::sync::{
        automerge::{AutomergeSyncError, from_automerge},
        background_errors::report_nonfatal,
        store_trait::{CrdtModel, DhtSubkey},
    },
    identity::models::SyncPointers,
    user::{self, User},
    veilid::core::parse_record_key,
    veilid::{dict_sync, store},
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
    /// Construct from an already-loaded `User` — avoids redundant `load_user` round-trip.
    /// Requires the user to have a non-empty DHT key and available session crypto.
    pub fn from_user(user: &User) -> Result<Self> {
        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }

        let key = parse_record_key(user.dht_key()).map_err(|e| anyhow!("Invalid DHT key: {e}"))?;

        let key_len = key.ref_value().ref_key().len();
        if key_len != 32 {
            return Err(anyhow!(
                "DHT key has invalid length {key_len} (expected 32) — likely corrupted"
            ));
        }

        let session = user::get_session_crypto(user.username());
        let keypair = session
            .as_ref()
            .map(|ctx| ctx.keypair.clone())
            .or_else(|| user.runtime.keypair.clone())
            .context("No keypair available")?;

        let secret = if let Some(ctx) = session {
            ctx.dht_secret.clone()
        } else {
            return Err(anyhow!("No DHT secret available without session crypto"));
        };

        Ok(Self {
            user: user.clone(),
            key,
            keypair,
            secret,
        })
    }

    /// Resolve context from a stored user record.
    ///
    /// Tries [`from_user`] first; falls back to async DHT secret derivation
    /// from the persisted password hash if no live session crypto is available.
    pub async fn for_user(username: &str) -> Result<Self> {
        let user = user::load_user(username)
            .await?
            .ok_or_else(|| anyhow!("User not found: {username}"))?;

        // Fast path: session crypto is available (common during active session).
        if let Ok(ctx) = Self::from_user(&user) {
            return Ok(ctx);
        }

        // Slow path: derive DHT secret from persisted password hash.
        if user.dht_key().is_empty() {
            return Err(anyhow!("User has no DHT key"));
        }
        let key = parse_record_key(user.dht_key()).map_err(|e| anyhow!("Invalid DHT key: {e}"))?;
        let keypair = user
            .runtime
            .keypair
            .clone()
            .context("No keypair available")?;
        let secret = user::dht_secret_for_username(username)
            .await
            .context("No DHT secret available")?;

        Ok(Self {
            user,
            key,
            keypair,
            secret,
        })
    }

    /// Account ID as bytes — the standard local `TableDB` key for per-user storage.
    pub fn key_bytes(&self) -> &[u8] {
        self.user.account_id().as_bytes()
    }

    // ── Identity sync methods ─────────────────────────────────────────

    /// Sync a `DhtSubkey` type (Profile, Security, `AppState`) to DHT.
    pub(crate) async fn sync_subkey<T: DhtSubkey + for<'a> From<&'a User>>(&self) -> Result<()> {
        T::from(&self.user)
            .write_to(self.key.clone(), Some(self.keypair.clone()), &self.secret)
            .await
    }

    /// Resolve child record key, load local automerge data, sync to child DHT record.
    pub(crate) async fn sync_child_crdt<T: CrdtModel>(&self) -> Result<()> {
        let child_key = super::record::resolve_child_key_for_id(
            self.key.clone(),
            &self.secret,
            &self.keypair,
            T::feature_id().as_str(),
            T::CHILD_SUBKEYS,
        )
        .await
        .context("resolve_child_key_for_id failed")?;

        let data = crate::helpers::sync::store_trait::load_local::<T>(self.key_bytes()).await?;

        let result = store::reconcile_write(
            child_key,
            Some(self.keypair.clone()),
            T::SUBKEY,
            &self.secret,
            false,
            &data,
        )
        .await;

        let schema_validation = result.as_ref().err().is_some_and(|e| {
            matches!(
                e,
                store::ReconcileWriteError::Automerge(AutomergeSyncError::SchemaValidation(_),)
            )
        });

        if schema_validation {
            warn!(
                "Stale child record for {}, clearing pointer and persisting",
                T::DISPLAY_NAME
            );
            let fid = T::feature_id();
            crate::helpers::session_phase::mutate_authenticated_user(|user| {
                if let Some(ref mut ptrs) = user.runtime.sync_pointers {
                    ptrs.remove_feature_record(&fid);
                }
            });
            if let Ok(Some(mut persisted_user)) = crate::user::load_user(self.user.username()).await
            {
                if let Some(ref mut ptrs) = persisted_user.runtime.sync_pointers {
                    ptrs.remove_feature_record(&fid);
                }
                if let Ok(bytes) = persisted_user.to_packed_capnp()
                    && let Err(persist_err) =
                        crate::user::store::store_user_bytes(self.user.username(), &bytes).await
                {
                    report_nonfatal(
                        "identity.context",
                        "Failed to persist cleared sync pointer after schema validation fallback",
                        persist_err,
                    );
                }
            }
        }

        result
            .map_err(anyhow::Error::from)
            .context("sync_to_dht failed")
    }

    /// Sync `SyncPointers` to DHT subkey 4.
    pub(crate) async fn sync_pointers(&self, payload: &[u8]) -> Result<()> {
        let pointers = from_automerge::<SyncPointers>(payload)?;
        store::reconcile_write(
            self.key.clone(),
            Some(self.keypair.clone()),
            4,
            &self.secret,
            true,
            &pointers,
        )
        .await
        .map_err(anyhow::Error::from)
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
