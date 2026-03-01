//! TOTP token models, storage, and sync utilities.

use crate::{
    helpers::{
        automerge::{from_automerge, reconcile_to_automerge},
        capnp::{pack, unpack},
    },
    models::generated::totp_capnp,
    veilid::sync_manager,
};
use anyhow::{Context, Result};
use autosurgeon::{Hydrate, Reconcile};
use std::time::{SystemTime, UNIX_EPOCH};
use totp_rs::Algorithm;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// DHT subkey for TOTP tokens (subkey 4 in identity record).
pub const SUBKEY_TOTP: u32 = 4;

/// A TOTP token with full metadata.
/// Used for both local storage and DHT sync (unified struct).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct TotpTokenData {
    pub issuer: String,
    pub account_name: String,
    pub secret: String,
    pub algorithm: String,
    pub digits: u32,
    pub period: u32,
    pub created_at: u64,
}

impl TotpTokenData {
    /// Creates a new TOTP token with current timestamp.
    pub fn new(
        issuer: String,
        account_name: String,
        secret: String,
        algorithm: Algorithm,
        digits: u32,
        period: u32,
    ) -> Result<Self> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("System time before Unix epoch")?
            .as_secs();

        Ok(Self {
            issuer,
            account_name,
            secret,
            algorithm: match algorithm {
                Algorithm::SHA1 => "SHA1",
                Algorithm::SHA256 => "SHA256",
                Algorithm::SHA512 => "SHA512",
            }
            .to_string(),
            digits,
            period,
            created_at: now,
        })
    }

    /// Converts stored algorithm string to totp-rs enum.
    pub fn to_algorithm(&self) -> Algorithm {
        match self.algorithm.as_str() {
            "SHA256" => Algorithm::SHA256,
            "SHA512" => Algorithm::SHA512,
            _ => Algorithm::SHA1,
        }
    }
}

/// List of TOTP tokens for a user.
#[derive(Debug, Clone, Default, Reconcile, Hydrate)]
pub struct TotpTokenList {
    pub tokens: Vec<TotpTokenData>,
}

impl TotpTokenList {
    pub fn add_token(&mut self, token: TotpTokenData) {
        self.tokens.push(token);
    }

    pub fn remove_token(&mut self, issuer: &str, account_name: &str) -> bool {
        let initial_len = self.tokens.len();
        self.tokens
            .retain(|t| !(t.issuer == issuer && t.account_name == account_name));
        self.tokens.len() < initial_len
    }
}

// ── Local storage (Table Store) ────────────────────────────────────────────

const TOTP_TABLE: &str = "oo_totp";
const TOTP_TABLE_COLS: u32 = 1;
const TOTP_COL: u32 = 0;

impl TotpTokenList {
    pub async fn load(username: &str) -> Result<Self> {
        let Some(bytes) = crate::veilid::table_store::load_opt(
            TOTP_TABLE,
            TOTP_TABLE_COLS,
            TOTP_COL,
            username.as_bytes(),
        )
        .await?
        else {
            return Ok(Self::default());
        };

        let tokens = unpack::<totp_capnp::TotpTokenList, _>(&bytes, |root| {
            let list = root.tokens().get();
            let mut tokens = Vec::with_capacity(list.len() as usize);

            for i in 0..list.len() {
                let token = list.at(i);
                tokens.push(TotpTokenData {
                    issuer: token.issuer().get().as_str()?.to_string(),
                    account_name: token.account_name().get().as_str()?.to_string(),
                    secret: token.secret().get().as_str()?.to_string(),
                    algorithm: token.algorithm().get().as_str()?.to_string(),
                    digits: token.digits(),
                    period: token.period(),
                    created_at: token.created_at(),
                });
            }

            Ok(tokens)
        })?;

        Ok(Self { tokens })
    }

    pub async fn save(&self, username: &str) -> Result<()> {
        let buf = pack::<totp_capnp::TotpTokenList>(|mut root| {
            let len: u32 = self.tokens.len().try_into().expect("token list overflow");
            let mut list = root.tokens().init(len);

            for (i, token) in self.tokens.iter().enumerate() {
                let idx: u32 = i.try_into().expect("token index overflow");
                let mut entry = list.at(idx).get();
                entry.issuer().set_str(&token.issuer);
                entry.account_name().set_str(&token.account_name);
                entry.secret().set_str(&token.secret);
                entry.algorithm().set_str(&token.algorithm);
                entry.digits().set(token.digits);
                entry.period().set(token.period);
                entry.created_at().set(token.created_at);
            }
        })?;

        crate::veilid::table_store::store(
            TOTP_TABLE,
            TOTP_TABLE_COLS,
            TOTP_COL,
            username.as_bytes(),
            &buf,
        )
        .await?;

        Ok(())
    }
}

// ── DHT Sync (CRDT-based) ───────────────────────────────────────────────

impl TotpTokenList {
    /// Syncs TOTP tokens to DHT (subkey 4 of identity record).
    pub async fn sync_to_dht(
        &self,
        dht_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing = sync_manager::read_subkey(dht_key.clone(), SUBKEY_TOTP, secret)
            .await
            .ok();

        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(dht_key, Some(keypair), SUBKEY_TOTP, &bytes, secret).await
    }

    /// Loads TOTP tokens from DHT (subkey 4 of identity record).
    pub async fn load_from_dht(dht_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes = sync_manager::read_subkey(dht_key, SUBKEY_TOTP, secret).await?;
        from_automerge(&bytes)
    }

    /// Merges remote tokens into local, preferring newer tokens on conflict.
    pub fn merge(&mut self, remote: &Self) {
        use std::collections::HashMap;

        let mut token_map: HashMap<(String, String), TotpTokenData> = HashMap::new();

        for token in &self.tokens {
            token_map.insert((token.issuer.clone(), token.account_name.clone()), token.clone());
        }

        for token in &remote.tokens {
            let key = (token.issuer.clone(), token.account_name.clone());
            if let Some(existing) = token_map.get(&key) {
                if token.created_at > existing.created_at {
                    token_map.insert(key, token.clone());
                }
            } else {
                token_map.insert(key, token.clone());
            }
        }

        self.tokens = token_map.into_values().collect();
    }
}
