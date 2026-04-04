//! TOTP token models, storage, and sync utilities.

use crate::{
    helpers::{
        async_utils::{now_epoch_millis, now_epoch_secs},
        capnp::{pack, unpack},
        sync::store_trait::{impl_dht_syncable, DhtSyncable, DhtSyncableChild, MergeableByKey},
        totp::TotpToken,
        user_ctx::UserCtx,
    },
    models::{generated::totp_capnp, pending_operation::OpType},
    identity::models::FeatureId,
    compression::codec::CompressionDomain,
};
use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use totp_rs::{Algorithm, Secret, TOTP};

/// Subkey index within the TOTP child DHT record.
const CHILD_SUBKEY: u32 = 0;

/// Current schema version for the `TotpTokenList` Cap'n Proto struct.
const SCHEMA_VERSION: u32 = 1;

/// Expected number of subkeys for the TOTP child record.
/// Bump this to trigger auto-migration via `ensure_child_record`.
pub const TOTP_EXPECTED_SUBKEYS: u16 = 1;

/// Hash algorithm for TOTP token generation.
///
/// Variant names match the strings stored in Cap'n Proto and automerge,
/// preserving backward compatibility with existing data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reconcile, Hydrate)]
pub enum TotpAlgorithm {
    SHA1,
    SHA256,
    SHA512,
}

impl TotpAlgorithm {
    /// String representation matching Cap'n Proto `Text` field values.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SHA1 => "SHA1",
            Self::SHA256 => "SHA256",
            Self::SHA512 => "SHA512",
        }
    }

    /// Parse from a stored string, defaulting to SHA1 for unknown values.
    #[must_use]
    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "SHA256" => Self::SHA256,
            "SHA512" => Self::SHA512,
            _ => Self::SHA1,
        }
    }
}

impl From<Algorithm> for TotpAlgorithm {
    fn from(a: Algorithm) -> Self {
        match a {
            Algorithm::SHA1 => Self::SHA1,
            Algorithm::SHA256 => Self::SHA256,
            Algorithm::SHA512 => Self::SHA512,
        }
    }
}

impl From<TotpAlgorithm> for Algorithm {
    fn from(a: TotpAlgorithm) -> Self {
        match a {
            TotpAlgorithm::SHA1 => Self::SHA1,
            TotpAlgorithm::SHA256 => Self::SHA256,
            TotpAlgorithm::SHA512 => Self::SHA512,
        }
    }
}

/// A TOTP token with full metadata.
/// Used for both local storage and DHT sync (unified struct).
#[derive(Debug, Clone, PartialEq, Eq, Reconcile, Hydrate)]
pub struct TotpTokenData {
    pub issuer: String,
    pub account_name: String,
    pub secret: String,
    pub algorithm: TotpAlgorithm,
    pub digits: u32,
    pub period: u32,
    pub created_at: u64,
    pub updated_at: u64,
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
        let now = now_epoch_secs();
        Self {
            issuer,
            account_name,
            secret,
            algorithm: algorithm.into(),
            digits,
            period,
            created_at: now,
            updated_at: now,
        }
    }

    fn to_totp(&self) -> Result<TOTP> {
        let secret = Secret::Encoded(self.secret.clone());
        let bytes = secret
            .to_bytes()
            .map_err(|e| anyhow::anyhow!("invalid secret: {e}"))?;
        TOTP::new(
            self.algorithm.into(),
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

    /// Returns seconds remaining in current TOTP window.
    /// When exactly on a period boundary, returns `period` (full window remaining).
    pub fn seconds_remaining(&self) -> u64 {
        if self.period == 0 {
            return 0;
        }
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
    pub last_updated: u64,
}

impl TotpTokenList {
    /// Adds a token, returning `false` if a duplicate (same issuer + account) already exists.
    pub fn add_token(&mut self, token: TotpTokenData) -> bool {
        if self.tokens.iter().any(|t| t.issuer == token.issuer && t.account_name == token.account_name) {
            return false;
        }
        self.last_updated = now_epoch_millis();
        self.tokens.push(token);
        true
    }

    /// Parses a URI and adds the token to the list.
    ///
    /// Returns the added token, or an error if parsing fails or the token is a duplicate.
    pub fn add_from_uri(&mut self, uri: &str) -> Result<TotpTokenData> {
        let token = crate::helpers::totp::parse_totp_uri(uri)?;
        let data = TotpTokenData::from(token);
        anyhow::ensure!(
            self.add_token(data.clone()),
            "Token for {}/{} already exists",
            data.issuer,
            data.account_name,
        );
        Ok(data)
    }

    pub fn remove_token(&mut self, issuer: &str, account_name: &str) -> bool {
        let initial_len = self.tokens.len();
        self.tokens
            .retain(|t| !(t.issuer == issuer && t.account_name == account_name));
        self.tokens.len() < initial_len
    }

    /// Persists changes locally and enqueues for DHT sync.
    pub async fn persist_and_sync(&self, ctx: &UserCtx) -> Result<()> {
        self.save_local_then_enqueue(ctx).await
    }
}

impl MergeableByKey for TotpTokenList {
    type Item = TotpTokenData;
    type Key = (String, String);

    fn items(&self) -> &[Self::Item] {
        &self.tokens
    }

    fn items_mut(&mut self) -> &mut Vec<Self::Item> {
        &mut self.tokens
    }

    fn item_key(item: &Self::Item) -> Self::Key {
        (item.issuer.clone(), item.account_name.clone())
    }

    fn item_timestamp(item: &Self::Item) -> u64 {
        item.updated_at.max(item.created_at)
    }

    fn sort_items(items: &mut [Self::Item]) {
        items.sort_by(|a, b| (&a.issuer, &a.account_name).cmp(&(&b.issuer, &b.account_name)));
    }

fn last_updated(&self) -> u64 {
    self.last_updated
}

fn set_last_updated(&mut self, ts: u64) {
    self.last_updated = ts;
}
}

impl DhtSyncableChild for TotpTokenList {
    fn feature_id() -> FeatureId { FeatureId::new("totp") }
    const CHILD_SUBKEYS: u16 = TOTP_EXPECTED_SUBKEYS;
}

// ── DhtSyncable via macro ───────────────────────────────────────────────

impl_dht_syncable!(TotpTokenList {
    table: "oo_totp",
    cols: 1,
    col: 0,
    subkey: CHILD_SUBKEY,
    domain: CompressionDomain::Structured,
    op_type: OpType::Totp,
    schema_version: SCHEMA_VERSION,
    type_name: "TotpTokenList",
    pack: pack_totp_list,
    unpack: unpack_totp_list,
});

// ── SyncModel ───────────────────────────────────────────────────────────

impl crate::sync::model::SyncModel for TotpTokenList {
    const ID: &'static str = "totp";
    const DISPLAY_NAME: &'static str = "TotpTokenList";
    const SCHEMA_VERSION: u32 = SCHEMA_VERSION;
    const CHILD_SUBKEYS: u16 = TOTP_EXPECTED_SUBKEYS;
    const SUBKEY: u32 = CHILD_SUBKEY;

    fn pack(&self) -> Result<Vec<u8>> { pack_totp_list(self) }
    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> { unpack_totp_list(bytes) }
}

// ── Cap'n Proto helpers ──────────────────────────────────────────────────

fn pack_totp_list(list: &TotpTokenList) -> Result<Vec<u8>> {
    pack::<totp_capnp::TotpTokenList>(|mut root| {
        root.schema_version().set(SCHEMA_VERSION);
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
            entry.algorithm().set_str(token.algorithm.as_str());
            entry.digits().set(token.digits);
            entry.period().set(token.period);
entry.created_at().set(token.created_at);
entry.updated_at().set(token.updated_at);
}
root.last_updated().set(list.last_updated);
})
}

fn unpack_totp_list(bytes: &[u8]) -> Result<(TotpTokenList, u32)> {
    unpack::<totp_capnp::TotpTokenList, _>(bytes, |root| {
        let list = root.tokens().get();
        let mut tokens = Vec::with_capacity(list.len() as usize);

        for i in 0..list.len() {
            let token = list.at(i);
            tokens.push(TotpTokenData {
                issuer: token.issuer().get().as_str()?.to_string(),
                account_name: token.account_name().get().as_str()?.to_string(),
                secret: token.secret().get().as_str()?.to_string(),
                algorithm: TotpAlgorithm::from_str_lossy(token.algorithm().get().as_str()?),
                digits: token.digits(),
                period: token.period(),
                created_at: token.created_at(),
                updated_at: token.updated_at(),
            });
        }

        Ok((TotpTokenList {
    tokens,
    last_updated: root.last_updated(),
}, root.schema_version()))
    })
}
