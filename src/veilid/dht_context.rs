//! DHT context wrapper for passing record key, keypair, and secret together.

use std::str::FromStr;

use anyhow::{anyhow, Context, Result};
use veilid_core::{KeyPair, RecordKey, SharedSecret, bytes};

use crate::{
    models::user::User,
    user::{dht_secret_for_username, get_session_crypto, load_user},
    veilid::{dht_store, compression::{self, CompressionDomain}},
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
    pub async fn for_user(username: &str) -> Result<Self> {
        let user = load_user(username)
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
            ctx.dht_secret
        } else {
            dht_secret_for_username(username)
                .await
                .context("No DHT secret available")?
        };

        Ok(Self { user, key, keypair, secret })
    }

    /// Fetches, decrypts, and decompresses data from a DHT subkey.
    pub async fn fetch_bytes(&self, subkey: u32, domain: Option<CompressionDomain>) -> Result<Option<bytes::Bytes>> {
        let domain_val = domain.unwrap_or(CompressionDomain::Structured);
        let data = dht_store::load_opt(self.key.clone(), subkey, &self.secret, true, domain_val).await?;
        Ok(data.map(bytes::Bytes::from))
    }

    /// Compresses, encrypts, and stores data to a DHT subkey.
    pub async fn store_bytes(&self, subkey: u32, data: &[u8], domain: Option<CompressionDomain>) -> Result<()> {
        let domain_val = domain.unwrap_or(CompressionDomain::Structured);
        let compressed = compression::compress(data.to_vec(), domain).await?;
        dht_store::store(self.key.clone(), subkey, &compressed, &self.secret, domain_val).await
    }
}
