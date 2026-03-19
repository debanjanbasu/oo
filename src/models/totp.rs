//! TOTP token models, storage, and sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_secs,
        automerge::{from_automerge, reconcile_to_automerge},
        capnp::{pack, unpack},
    },
    models::generated::totp_capnp,
    veilid::{sync_manager, table_store},
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use std::collections::HashMap;
use totp_rs::Algorithm;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

/// Subkey index within the TOTP child DHT record.
const CHILD_SUBKEY: u32 = 0;

/// Expected number of subkeys for the TOTP child record.
/// Bump this to trigger auto-migration via `ensure_child_record`.
pub const TOTP_EXPECTED_SUBKEYS: u16 = 1;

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
    ) -> Self {
        Self {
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
            created_at: now_epoch_secs(),
        }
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
        let Some(bytes) = table_store::load_opt(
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
            #[allow(clippy::cast_possible_truncation)]
            let len = self.tokens.len() as u32;
            let mut list = root.tokens().init(len);

            for (i, token) in self.tokens.iter().enumerate() {
                #[allow(clippy::cast_possible_truncation)]
                let idx = i as u32;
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

        table_store::store(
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
    /// Syncs TOTP tokens to the TOTP child DHT record.
    pub async fn sync_to_dht(
        &self,
        totp_record_key: RecordKey,
        keypair: KeyPair,
        secret: &SharedSecret,
    ) -> Result<()> {
        let existing = sync_manager::read_subkey(totp_record_key.clone(), CHILD_SUBKEY, secret)
            .await
            .ok();

        let bytes = reconcile_to_automerge(existing.as_deref(), self)?;
        sync_manager::write_subkey(totp_record_key, Some(keypair), CHILD_SUBKEY, &bytes, secret).await
    }

    /// Loads TOTP tokens from the TOTP child DHT record.
    pub async fn load_from_dht(totp_record_key: RecordKey, secret: &SharedSecret) -> Result<Self> {
        let bytes = sync_manager::read_subkey(totp_record_key, CHILD_SUBKEY, secret).await?;
        from_automerge(&bytes)
    }

    /// Merges remote tokens into local, preferring newer tokens on conflict.
    /// Returns `true` if any tokens changed.
    pub fn merge(&mut self, remote: &Self) -> bool {
        if remote.tokens.is_empty() {
            return false;
        }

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

        let mut new_tokens: Vec<TotpTokenData> = token_map.into_values().collect();
        new_tokens.sort_by(|a, b| (&a.issuer, &a.account_name).cmp(&(&b.issuer, &b.account_name)));

        let mut old_sorted = self.tokens.clone();
        old_sorted.sort_by(|a, b| (&a.issuer, &a.account_name).cmp(&(&b.issuer, &b.account_name)));

        let changed = old_sorted != new_tokens;
        self.tokens = new_tokens;
        changed
    }
}
