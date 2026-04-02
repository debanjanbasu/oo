//! DHT context wrapper for passing record key, keypair, and secret together.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    helpers::sync::store_trait::DhtSyncable,
    models::{
        pending_operation::{OpType, PendingOperation},
        user::User,
    },
    user::{dht_secret_for_username, get_session_crypto, load_user},
    veilid::{pending_ops, sync_queue},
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

    /// Username as string slice.
    pub fn username(&self) -> &str {
        self.user.username()
    }

    /// Username as bytes — the standard local TableDB key.
    pub fn key_bytes(&self) -> &[u8] {
        self.user.username().as_bytes()
    }

    /// The primary public write method for all `DhtSyncable` types.
    ///
    /// Pipeline: save local → enqueue for background DHT sync.
    /// Uses username bytes as the local storage key.
    pub async fn persist<T: DhtSyncable>(&self, data: &T) -> Result<()> {
        data.save_local_then_enqueue(self.key_bytes(), self.username()).await
    }

    /// Persist with a custom local storage key and DHT target.
    ///
    /// Used for conversation-specific data (e.g. `ChatMessageList`) where
    /// the local key and DHT record key differ from the identity record.
    pub async fn persist_to<T: DhtSyncable>(
        &self,
        data: &T,
        local_key: &[u8],
        target_key: &str,
    ) -> Result<()> {
        data.save_local(local_key).await?;
        data.enqueue_with_target(self.username(), target_key).await
    }

    /// Enqueue a user-level sync operation (profile, security, etc.).
    ///
    /// No data payload — the drain loop loads the latest User from local storage.
    pub async fn enqueue_user(&self, op_type: OpType) -> Result<()> {
        if self.user.dht_key().is_empty() {
            return Ok(());
        }
        let seq = pending_ops::next_sequence_number().await?;
        let op = PendingOperation::new(self.username(), op_type, Vec::new(), seq);
        pending_ops::enqueue(op).await?;
        sync_queue::notify_sync();
        debug!("enqueued {op_type:?} for {}", self.username());
        Ok(())
    }
}
