//! TOTP token models, storage, and sync utilities.

use crate::{
    helpers::{
        async_utils::now_epoch_secs,
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, DhtSyncable, DhtSyncableChild, Mergeable},
        totp::TotpToken,
    },
    models::{generated::totp_capnp, pending_operation::OpType, sync::SyncPointers},
    veilid::compression::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use totp_rs::{Algorithm, Secret, TOTP};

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

    fn to_totp(&self) -> Result<TOTP> {
        let secret = Secret::Encoded(self.secret.clone());
        let bytes = secret
            .to_bytes()
            .map_err(|e| anyhow::anyhow!("invalid secret: {e}"))?;
        TOTP::new(
            self.to_algorithm(),
            self.digits as usize,
            0,
            u64::from(self.period),
            bytes,
        )
        .map_err(|e| anyhow::anyhow!("failed to build TOTP: {e}"))
    }

    pub fn calculate_token(&self) -> Result<String> {
        Ok(self.to_totp()?.generate(now_epoch_secs()))
    }

    pub fn seconds_remaining(&self) -> u64 {
        let now = now_epoch_secs();
        let period = u64::from(self.period);
        period - (now % period)
    }
}

impl From<TotpToken> for TotpTokenData {
    fn from(t: TotpToken) -> Self {
        Self::new(
            t.issuer,
            t.account_name,
            t.secret,
            t.algorithm,
            u32::try_from(t.digits).unwrap_or(6),
            u32::try_from(t.period).unwrap_or(30),
        )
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

    /// Parses a URI and adds the token to the list.
    pub fn add_from_uri(&mut self, uri: &str) -> Result<TotpTokenData> {
        let token = crate::helpers::totp::parse_totp_uri(uri)?;
        let data = TotpTokenData::from(token);
        self.add_token(data.clone());
        Ok(data)
    }

    pub fn remove_token(&mut self, issuer: &str, account_name: &str) -> bool {
        let initial_len = self.tokens.len();
        self.tokens
            .retain(|t| !(t.issuer == issuer && t.account_name == account_name));
        self.tokens.len() < initial_len
    }

    /// Persists changes locally and enqueues for DHT sync.
    pub async fn persist_and_sync(&self, username: &str) -> Result<()> {
        self.save_local_then_enqueue(username.as_bytes(), username).await
    }
}

impl Mergeable for TotpTokenList {
    fn merge(&mut self, remote: &Self) -> bool {
        if remote.tokens.is_empty() {
            return false;
        }
        let mut changed = false;
        for remote_token in &remote.tokens {
            if let Some(existing) = self.tokens.iter_mut().find(|t| {
                t.issuer == remote_token.issuer && t.account_name == remote_token.account_name
            }) {
                if remote_token.created_at > existing.created_at {
                    *existing = remote_token.clone();
                    changed = true;
                }
            } else {
                self.tokens.push(remote_token.clone());
                changed = true;
            }
        }
        if changed {
            self.tokens
                .sort_by(|a, b| (&a.issuer, &a.account_name).cmp(&(&b.issuer, &b.account_name)));
        }
        changed
    }
}

impl DhtSyncableChild for TotpTokenList {
    const FEATURE_ID: &'static str = "totp";
    const CHILD_SUBKEYS: u16 = TOTP_EXPECTED_SUBKEYS;

    fn child_pointer(pointers: &SyncPointers) -> Option<&crate::models::sync::ChildPointer> {
        pointers.totp.as_ref()
    }

    fn set_child_pointer(pointers: &mut SyncPointers, cp: crate::models::sync::ChildPointer) {
        pointers.totp = Some(cp);
    }
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(TotpTokenList {
    table: "oo_totp",
    cols: 1,
    col: 0,
    subkey: CHILD_SUBKEY,
    domain: CompressionDomain::Structured,
    op_type: OpType::Totp,
    pack: pack_totp_list,
    unpack: unpack_totp_list,
});

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_totp_list(list: &TotpTokenList) -> Result<Vec<u8>> {
    pack::<totp_capnp::TotpTokenList>(|mut root| {
        #[allow(clippy::cast_possible_truncation)]
        let len = list.tokens.len() as u32;
        let mut tokens = root.tokens().init(len);

        for (i, token) in list.tokens.iter().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            let mut entry = tokens.at(idx).get();
            entry.issuer().set_str(&token.issuer);
            entry.account_name().set_str(&token.account_name);
            entry.secret().set_str(&token.secret);
            entry.algorithm().set_str(&token.algorithm);
            entry.digits().set(token.digits);
            entry.period().set(token.period);
            entry.created_at().set(token.created_at);
        }
    })
}

fn unpack_totp_list(bytes: &[u8]) -> Result<TotpTokenList> {
    unpack::<totp_capnp::TotpTokenList, _>(bytes, |root| {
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

        Ok(TotpTokenList { tokens })
    })
}
