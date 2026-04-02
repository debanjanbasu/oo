//! DHT context wrapper for passing record key, keypair, and secret together.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    models::user::User,
    user::{dht_secret_for_username, get_session_crypto, load_user},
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
}
