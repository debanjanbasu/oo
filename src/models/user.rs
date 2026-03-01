//! User model, credential management, and keypair encryption/decryption.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use crate::{
    helpers::{
        capnp::{pack, unpack},
        encryption::app_pepper,
        login_signup::{validate_password, validate_username},
        post_register::validate_pin,
    },
    models::generated::user_capnp,
    veilid::{dht_sync, table_store},
    veilid::veilid_core::get_veilid_api,
};
use anyhow::{Context, Result, bail};
use dioxus::logger::tracing::warn;
use std::{
    collections::HashMap,
    mem,
    str,
    str::FromStr,
    sync::{OnceLock, RwLock},
};
use veilid_core::{KeyPair, Nonce, SharedSecret, VALID_CRYPTO_KINDS};

/// Obtains the default async crypto system from Veilid.
/// Binds the `Crypto` owner so the returned guard lives long enough.
macro_rules! crypto {
    ($binding:ident) => {
        let $binding = get_veilid_api().await?.crypto()?;
        let $binding = $binding
            .get_async(VALID_CRYPTO_KINDS[0])
            .context("no supported crypto kind")?;
    };
}

/// Internal helpers for reading/writing user rows in Veilid's table store.
/// Internal helpers for reading/writing user rows in Veilid's table store.
pub mod store {
    use super::{get_veilid_api, table_store};
    use anyhow::Result;

    const USER_TABLE: &str = "oo_users";
    const USER_TABLE_COLS: u32 = 2;
    const COL_USER: u32 = 0;
    const COL_PASSWORD_HASH: u32 = 1;

    const SESSION_TABLE: &str = "oo_session";
    const SESSION_TABLE_COLS: u32 = 1;
    const SESSION_COL: u32 = 0;
    const LAST_ACTIVE_KEY: &[u8] = b"last_active";

    const fn key(username: &str) -> &[u8] {
        username.as_bytes()
    }

    pub async fn ensure_initialized() -> anyhow::Result<()> {
        get_veilid_api().await.map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(())
    }

    pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
        table_store::load_opt(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username)).await
    }

    pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()> {
        table_store::store(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username), bytes).await
    }

    pub async fn load_password_hash_opt(username: &str) -> Result<Option<Vec<u8>>> {
        table_store::load_opt(
            USER_TABLE,
            USER_TABLE_COLS,
            COL_PASSWORD_HASH,
            key(username),
        )
        .await
    }

    pub async fn store_password_hash(username: &str, password_hash: &[u8]) -> Result<()> {
        table_store::store(
            USER_TABLE,
            USER_TABLE_COLS,
            COL_PASSWORD_HASH,
            key(username),
            password_hash,
        )
        .await
    }

    pub async fn delete_password_hash(username: &str) -> Result<()> {
        table_store::delete(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH, key(username)).await
    }

    pub async fn store_last_active(username: &str) -> Result<()> {
        table_store::store(
            SESSION_TABLE,
            SESSION_TABLE_COLS,
            SESSION_COL,
            LAST_ACTIVE_KEY,
            key(username),
        )
        .await
    }

    pub async fn load_last_active() -> Result<Option<String>> {
        let Some(bytes) = table_store::load_opt(
            SESSION_TABLE,
            SESSION_TABLE_COLS,
            SESSION_COL,
            LAST_ACTIVE_KEY,
        )
        .await?
        else {
            return Ok(None);
        };
        Ok(Some(String::from_utf8(bytes)?))
    }

    pub async fn clear_last_active() -> Result<()> {
        table_store::delete(SESSION_TABLE, SESSION_TABLE_COLS, SESSION_COL, LAST_ACTIVE_KEY).await
    }
}

/// In-memory crypto context for the active user session.
#[derive(Clone)]
pub struct SessionCrypto {
    pub keypair: KeyPair,
    pub dht_secret: SharedSecret,
    created_at: std::time::Instant,
}

/// Session expiry duration (24 hours)
const SESSION_TTL: std::time::Duration = std::time::Duration::from_hours(24);

static SESSION_CRYPTO: OnceLock<RwLock<HashMap<String, SessionCrypto>>> = OnceLock::new();

fn session_crypto_map() -> &'static RwLock<HashMap<String, SessionCrypto>> {
    SESSION_CRYPTO.get_or_init(|| RwLock::new(HashMap::new()))
}

fn set_session_crypto(username: &str, keypair: KeyPair, dht_secret: SharedSecret) {
    if let Ok(mut map) = session_crypto_map().write() {
        map.insert(
            username.to_string(),
            SessionCrypto {
                keypair,
                dht_secret,
                created_at: std::time::Instant::now(),
            },
        );
    }
}

/// Get session crypto for a username.
pub fn get_session_crypto(username: &str) -> Option<SessionCrypto> {
    let map = session_crypto_map().read().ok()?;
    let session = map.get(username)?;

    // Check if session has expired
    if session.created_at.elapsed() > SESSION_TTL {
        drop(map);
        clear_session_crypto(username);
        return None;
    }

    Some(session.clone())
}

fn clear_session_crypto(username: &str) {
    if let Ok(mut map) = session_crypto_map().write() {
        map.remove(username);
    }
}

/// Local user profile, stored as packed Cap'n Proto in Veilid's table store.
///
/// The `keypair` field is only populated after a successful login (decryption).
#[derive(Clone, Debug, Default)]
pub struct User {
    username: String,
    keypair_encrypted: Vec<u8>,
    nonce: Vec<u8>,
    dht_key: String,
    dob: i32,
    pin_hash: String,
    terms_accepted: bool,
    biometrics_enabled: bool,
    /// Decrypted Veilid keypair; `None` until the user logs in.
    pub keypair: Option<KeyPair>,
}

impl User {
    #[must_use]
    pub fn username(&self) -> &str {
        &self.username
    }
    #[must_use]
    pub fn dht_key(&self) -> &str {
        &self.dht_key
    }
    #[must_use]
    pub const fn terms_accepted(&self) -> bool {
        self.terms_accepted
    }
    #[must_use]
    pub const fn dob_yyyymmdd(&self) -> i32 {
        self.dob
    }
    #[must_use]
    pub fn pin_hash(&self) -> &str {
        &self.pin_hash
    }
    #[must_use]
    pub const fn has_pin(&self) -> bool {
        !self.pin_hash.is_empty()
    }
    #[must_use]
    pub const fn biometrics_enabled(&self) -> bool {
        self.biometrics_enabled
    }
    #[must_use]
    pub fn nonce(&self) -> &[u8] {
        &self.nonce
    }
    #[must_use]
    pub fn keypair_encrypted(&self) -> &[u8] {
        &self.keypair_encrypted
    }
    pub const fn set_dob(&mut self, dob_yyyymmdd: i32) {
        self.dob = dob_yyyymmdd;
    }
    pub fn set_pin_hash(&mut self, pin_hash: &str) {
        self.pin_hash = pin_hash.to_string();
    }
    pub const fn set_biometrics_enabled(&mut self, enabled: bool) {
        self.biometrics_enabled = enabled;
    }
    pub const fn set_terms_accepted(&mut self, accepted: bool) {
        self.terms_accepted = accepted;
    }
    /// Returns `true` if the user still needs to complete post-registration steps.
    #[must_use]
    pub const fn needs_onboarding(&self) -> bool {
        let security_satisfied = self.biometrics_enabled || !self.pin_hash.is_empty();
        !self.terms_accepted || !security_satisfied || self.dob == 0
    }

    pub fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        pack::<user_capnp::User>(|mut root| {
            root.username().set_str(&self.username);
            let mut key_pair = root.key_pair().init();
            key_pair.ciphertext().set_slice(&self.keypair_encrypted);
            key_pair.nonce().set_slice(&self.nonce);
            root.dht_key().set_str(&self.dht_key);
            root.dob().set(self.dob);
            root.pin_hash().set_str(&self.pin_hash);
            root.terms_accepted().set(self.terms_accepted);
            root.biometrics_enabled().set(self.biometrics_enabled);
        })
    }

    fn from_packed_capnp(bytes: &[u8]) -> Result<Self> {
        unpack::<user_capnp::User, _>(bytes, |root| {
            let key_pair = root.key_pair().get();
            Ok(Self {
                username: root.username().get().as_str()?.to_string(),
                keypair_encrypted: key_pair.ciphertext().get().as_slice().to_vec(),
                nonce: key_pair.nonce().get().as_slice().to_vec(),
                dht_key: root.dht_key().get().as_str()?.to_string(),
                dob: root.dob(),
                pin_hash: root.pin_hash().get().as_str()?.to_string(),
                terms_accepted: root.terms_accepted(),
                biometrics_enabled: root.biometrics_enabled(),
                keypair: None,
            })
        })
    }
}

/// Outcome of a credential check against the local store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialCheck {
    /// Credentials valid; keypair decrypted successfully.
    Success,
    /// Password hash did not decrypt the stored keypair.
    Incorrect,
    /// No user record for the given username.
    NotFound,
}

/// Loads a user from local storage by username.
pub async fn load_user(username: &str) -> Result<Option<User>> {
    load_user_opt(username).await
}

async fn load_user_opt(username: &str) -> Result<Option<User>> {
    let Some(bytes) = store::load_user_bytes_opt(username).await? else {
        return Ok(None);
    };
    Ok(Some(User::from_packed_capnp(&bytes)?))
}

async fn store_user(user: &User) -> Result<()> {
    store::store_user_bytes(user.username(), &user.to_packed_capnp()?).await
}

async fn hash_pin(pin: &str) -> Result<String> {
    crypto!(crypto);
    let salt = crypto.random_nonce().await;
    Ok(crypto.hash_password(pin.as_bytes(), salt.bytes()).await?)
}

/// Verifies a plaintext PIN against a stored Argon2 PHC hash.
pub async fn verify_pin_hash(pin: &str, pin_hash: &str) -> Result<bool> {
    if pin_hash.is_empty() {
        return Ok(false);
    }
    crypto!(crypto);
    Ok(crypto.verify_password(pin.as_bytes(), pin_hash).await?)
}

/// Verifies a PIN against the locally stored user hash.
pub async fn verify_pin(username: &str, pin: &str) -> Result<bool> {
    store::ensure_initialized().await?;
    let Some(user) = load_user_opt(username).await? else {
        return Ok(false);
    };
    verify_pin_hash(pin, user.pin_hash()).await
}

/// Clears the remembered session for the given user (password hash + last-active).
pub async fn logout(username: &str) {
    clear_session_crypto(username);
    let _ = store::delete_password_hash(username).await;
    let _ = store::clear_last_active().await;
}

/// Attempts to auto-login a remembered user by loading a stored password hash.
pub async fn hydrate_remembered_user() -> Result<Option<User>> {
    store::ensure_initialized().await?;
    let Some(username) = store::load_last_active().await? else {
        return Ok(None);
    };
    let Some(password_hash) = store::load_password_hash_opt(&username).await? else {
        return Ok(None);
    };
    login_with_password_hash(&username, &password_hash, true)
        .await
        .map(Some)
}

/// Creates a new user: generates a Veilid keypair, encrypts it with the
/// password-derived secret, and stores the result in the table store.
pub async fn signup(username: &str, password: &str, remember_me: bool) -> Result<User> {
    if !validate_username(username) {
        bail!("Invalid username");
    }
    if !validate_password(password) {
        bail!("Invalid password");
    }
    if load_user_opt(username).await?.is_some() {
        bail!("User already exists");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    let keypair = crypto.generate_keypair().await;
    let mut keypair_encrypted = keypair.to_string().into_bytes();
    let nonce = crypto.random_nonce().await;
    let dht_secret = crypto
        .derive_shared_secret(password_hash.as_bytes(), pepper)
        .await?;
    crypto
        .encrypt_in_place_aead(&mut keypair_encrypted, &nonce, &dht_secret, None)
        .await?;
    let user = User {
        username: username.to_string(),
        keypair_encrypted,
        nonce: nonce.bytes().to_vec(),
        dht_key: String::new(),
        dob: 0,
        pin_hash: String::new(),
        terms_accepted: false,
        biometrics_enabled: false,
        keypair: Some(keypair.clone()),
    };
    store_user(&user).await?;
    set_session_crypto(username, keypair, dht_secret);
    if remember_me {
        store::store_password_hash(username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(username).await?;
    Ok(user)
}

/// Checks whether the given credentials match a stored user.
pub async fn check_credentials(
    username: &str,
    password: &str,
    remember_me: bool,
) -> Result<(CredentialCheck, Option<User>)> {
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    match try_login(username, password_hash.as_bytes(), Some(remember_me)).await {
        Ok(user) => Ok((CredentialCheck::Success, Some(user))),
        Err(LoginResult::NotFound) => Ok((CredentialCheck::NotFound, None)),
        Err(LoginResult::Incorrect) => Ok((CredentialCheck::Incorrect, None)),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

/// Verifies a password against the local user without mutating remember-me/session state.
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    match try_login(username, password_hash.as_bytes(), None).await {
        Ok(_) => Ok(true),
        Err(LoginResult::NotFound | LoginResult::Incorrect) => Ok(false),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

/// Persists onboarding fields (DOB, PIN, terms, biometrics) for an existing user.
/// Also creates the DHT identity record if not yet set.
pub async fn update_onboarding(
    username: &str,
    dob_yyyymmdd: i32,
    pin: &str,
    terms_accepted: bool,
    biometrics_enabled: bool,
) -> Result<User> {
    if !pin.is_empty() && !validate_pin(pin) {
        bail!("Invalid PIN");
    }
    store::ensure_initialized().await?;
    let mut user = load_user_opt(username).await?.context("user not found")?;
    if !pin.is_empty() {
        user.pin_hash = hash_pin(pin).await?;
    } else if user.pin_hash.is_empty() {
        bail!("Invalid PIN");
    }
    user.dob = dob_yyyymmdd;
    user.terms_accepted = terms_accepted;
    user.biometrics_enabled = biometrics_enabled;

    // Create DHT identity record on first onboarding completion
    let default_app_state = crate::models::app_state::AppState::default();
    if user.dht_key.is_empty()
        && let Some(secret) = dht_secret_for_username(username).await
        && let Ok(key) =
            dht_sync::create_identity_record(&user, &default_app_state, &secret).await
    {
        let _ = dht_sync::create_directory_entry(&user.username, &key).await;
        user.dht_key = key.to_string();
    }

    store_user(&user).await?;
    let Some(password_hash) = store::load_password_hash_opt(username).await? else {
        if user.keypair.is_none() {
            user.keypair = get_session_crypto(username).map(|session| session.keypair);
        }
        return Ok(user);
    };
    if password_hash.is_empty() {
        if user.keypair.is_none() {
            user.keypair = get_session_crypto(username).map(|session| session.keypair);
        }
        return Ok(user);
    }
    login_with_password_hash(username, &password_hash, true).await
}

/// Updates the user's PIN and biometrics preference.
/// Syncs security subkey to DHT in the background.
pub async fn update_security(
    username: &str,
    pin: &str,
    biometrics_enabled: bool,
) -> Result<User> {
    if !pin.is_empty() && !validate_pin(pin) {
        bail!("Invalid PIN");
    }
    store::ensure_initialized().await?;
    let mut user = load_user_opt(username).await?.context("user not found")?;
    if !pin.is_empty() {
        user.pin_hash = hash_pin(pin).await?;
    }
    user.biometrics_enabled = biometrics_enabled;
    store_user(&user).await?;
    queue_or_sync_security(&user).await;
    Ok(user)
}

/// Updates only the user's biometrics preference without changing PIN hash.
pub async fn update_biometrics(username: &str, biometrics_enabled: bool) -> Result<User> {
    update_security(username, "", biometrics_enabled).await
}

/// Updates the user's date of birth.
/// Syncs profile subkey to DHT in the background or queues if offline.
pub async fn update_dob(username: &str, dob_yyyymmdd: i32) -> Result<()> {
    store::ensure_initialized().await?;
    let mut user = load_user_opt(username).await?.context("user not found")?;
    user.dob = dob_yyyymmdd;
    store_user(&user).await?;
    queue_or_sync_profile(&user).await;
    Ok(())
}

/// Changes the user's password by re-encrypting the keypair.
///
/// Verifies the old password by decrypting the stored keypair, then
/// re-encrypts it with the new password-derived secret. If "remember me"
/// is active, the stored password hash is also updated.
pub async fn change_password(username: &str, old_password: &str, new_password: &str) -> Result<()> {
    if !validate_password(new_password) {
        bail!("Invalid new password");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let mut user = load_user_opt(username).await?.context("user not found")?;

    // Decrypt keypair with old password
    let mut data = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    let old_hash = crypto.hash_password(old_password.as_bytes(), pepper).await?;
    let old_secret = crypto
        .derive_shared_secret(old_hash.as_bytes(), pepper)
        .await?;
    let old_nonce = Nonce::new(nonce_bytes.as_slice());
    crypto
        .decrypt_in_place_aead(&mut data, &old_nonce, &old_secret, None)
        .await
        .map_err(|_| anyhow::anyhow!("Incorrect password"))?;
    let keypair = KeyPair::from_str(str::from_utf8(&data).context("Invalid keypair data")?)
        .context("Invalid keypair")?;

    // Re-encrypt with new password
    let new_hash = crypto.hash_password(new_password.as_bytes(), pepper).await?;
    let new_secret = crypto
        .derive_shared_secret(new_hash.as_bytes(), pepper)
        .await?;
    let new_nonce = crypto.random_nonce().await;
    crypto
        .encrypt_in_place_aead(&mut data, &new_nonce, &new_secret, None)
        .await?;

    user.keypair_encrypted = data;
    user.nonce = new_nonce.bytes().to_vec();
    store_user(&user).await?;

    // Update stored hash if the user has "remember me" active
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
    {
        store::store_password_hash(username, new_hash.as_bytes()).await?;
    }
    set_session_crypto(username, keypair, new_secret);
    Ok(())
}

async fn login_with_password_hash(
    username: &str,
    password_hash: &[u8],
    remember_me: bool,
) -> Result<User> {
    try_login(username, password_hash, Some(remember_me))
        .await
        .map_err(|err| match err {
            LoginResult::Incorrect | LoginResult::NotFound => {
                anyhow::anyhow!("invalid credentials")
            }
            LoginResult::Other(err) => err,
        })
}

/// Internal error type for login attempts.
enum LoginResult {
    NotFound,
    Incorrect,
    Other(anyhow::Error),
}

impl From<anyhow::Error> for LoginResult {
    fn from(value: anyhow::Error) -> Self {
        Self::Other(value)
    }
}

impl From<veilid_core::VeilidAPIError> for LoginResult {
    fn from(value: veilid_core::VeilidAPIError) -> Self {
        Self::Other(value.into())
    }
}

/// Decrypts the stored keypair using the password hash and AEAD.
///
/// Flow: load user → derive shared secret from password hash + pepper →
/// AEAD-decrypt the keypair ciphertext → validate the keypair → return user.
async fn try_login(
    username: &str,
    password_hash: &[u8],
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let Some(mut user) = load_user_opt(username).await? else {
        return Err(LoginResult::NotFound);
    };
    let mut encrypted = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    crypto!(crypto);
    let pepper = app_pepper()?;
    let shared_secret = crypto.derive_shared_secret(password_hash, pepper).await?;
    let nonce = Nonce::new(nonce_bytes.as_slice());
    if crypto
        .decrypt_in_place_aead(&mut encrypted, &nonce, &shared_secret, None)
        .await
        .is_err()
    {
        return Err(LoginResult::Incorrect);
    }
    let Ok(keypair_str) = str::from_utf8(&encrypted) else {
        return Err(LoginResult::Incorrect);
    };
    let Ok(keypair) = KeyPair::from_str(keypair_str) else {
        return Err(LoginResult::Incorrect);
    };
    if !crypto
        .validate_keypair(&keypair.key(), &keypair.secret())
        .await?
    {
        return Err(LoginResult::Incorrect);
    }
    set_session_crypto(username, keypair.clone(), shared_secret.clone());
    if let Some(remember_me) = remember_me {
        if remember_me {
            store::store_password_hash(username, password_hash).await?;
        } else {
            store::delete_password_hash(username).await?;
        }
        store::store_last_active(username).await?;
    }
    user.keypair = Some(keypair);
    Ok(user)
}

// ── Background DHT sync helpers ──────────────────────────────────────

/// Derives a DHT secret for a username from session memory or persisted hash.
pub async fn dht_secret_for_username(username: &str) -> Option<SharedSecret> {
    if let Some(session) = get_session_crypto(username) {
        return Some(session.dht_secret);
    }
    let hash = store::load_password_hash_opt(username).await.ok()??;
    dht_sync::derive_dht_secret(&hash).await.ok()
}

/// Parses the user's `dht_key` string into a `RecordKey`.
fn parse_dht_key(user: &User) -> Option<veilid_core::RecordKey> {
    if user.dht_key().is_empty() {
        return None;
    }
    veilid_core::RecordKey::from_str(user.dht_key()).ok()
}

async fn queue_or_sync_profile(user: &User) {
    use crate::NETWORK_STATUS;
    use dioxus::prelude::ReadableExt;

    if user.dht_key().is_empty() {
        return;
    }

    let status = NETWORK_STATUS.read();
    if status.is_attached && status.public_internet_ready {
        if let Err(e) = do_sync_profile(user).await {
            warn!("Direct sync failed, enqueueing: {}", e);
            enqueue_profile_op(user).await;
        }
    } else {
        enqueue_profile_op(user).await;
    }
}

async fn queue_or_sync_security(user: &User) {
    use crate::NETWORK_STATUS;
    use dioxus::prelude::ReadableExt;

    if user.dht_key().is_empty() {
        return;
    }

    let status = NETWORK_STATUS.read();
    if status.is_attached && status.public_internet_ready {
        if let Err(e) = do_sync_security(user).await {
            warn!("Direct sync failed, enqueueing: {}", e);
            enqueue_security_op(user).await;
        }
    } else {
        enqueue_security_op(user).await;
    }
}

async fn do_sync_profile(user: &User) -> anyhow::Result<()> {
    let Some((key, keypair, secret)) = dht_context(user).await else {
        return Err(anyhow::anyhow!("No DHT context"));
    };
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_profile(key, &sync_user, &secret).await
}

async fn do_sync_security(user: &User) -> anyhow::Result<()> {
    let Some((key, keypair, secret)) = dht_context(user).await else {
        return Err(anyhow::anyhow!("No DHT context"));
    };
    let mut sync_user = user.clone();
    sync_user.keypair = Some(keypair);
    dht_sync::sync_security(key, &sync_user, &secret).await
}

async fn enqueue_profile_op(user: &User) {
    use crate::{
        helpers::automerge::reconcile_to_automerge,
        models::{pending_operation::{OpType, PendingOperation}, sync::SyncProfile},
        veilid::pending_ops,
    };

    let profile = SyncProfile {
        username: user.username().to_string(),
        dob: user.dob_yyyymmdd(),
        terms_accepted: user.terms_accepted(),
    };
    if let Ok(payload) = reconcile_to_automerge(None, &profile) {
        let op = PendingOperation::new(user.username(), OpType::Profile, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

async fn enqueue_security_op(user: &User) {
    use crate::{
        helpers::automerge::reconcile_to_automerge,
        models::{pending_operation::{OpType, PendingOperation}, sync::SyncSecurity},
        veilid::pending_ops,
    };

    let security = SyncSecurity {
        pin_hash: user.pin_hash().as_bytes().to_vec(),
        biometrics_enabled: user.biometrics_enabled(),
    };
    if let Ok(payload) = reconcile_to_automerge(None, &security) {
        let op = PendingOperation::new(user.username(), OpType::Security, payload);
        let _ = pending_ops::enqueue(op).await;
    }
}

/// Returns the DHT key, writer keypair, and secret for a user.
async fn dht_context(user: &User) -> Option<(veilid_core::RecordKey, KeyPair, SharedSecret)> {
    let key = parse_dht_key(user)?;
    let username = user.username();
    let session = get_session_crypto(username);
    let keypair = session
        .as_ref()
        .map(|ctx| ctx.keypair.clone())
        .or_else(|| user.keypair.clone())?;
    let secret = if let Some(ctx) = session {
        ctx.dht_secret
    } else {
        dht_secret_for_username(username).await?
    };
    Some((key, keypair, secret))
}

// ── New-device login (pairing) ───────────────────────────────────────

/// Creates a local user from a pairing payload (DHT key + keypair + password).
///
/// Pulls identity from DHT, re-encrypts the keypair with the provided
/// password, and stores the user locally.
pub async fn new_device_login(
    dht_key: veilid_core::RecordKey,
    keypair: KeyPair,
    password: &str,
    remember_me: bool,
) -> Result<User> {
    if !validate_password(password) {
        bail!("Invalid password");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    let dht_secret = crypto
        .derive_shared_secret(password_hash.as_bytes(), pepper)
        .await?;

    // Pull identity from DHT
    let (profile, security, _app_state) =
        dht_sync::sync_from_dht(dht_key.clone(), &dht_secret).await?;

    // Re-encrypt the keypair with this device's password
    let mut keypair_bytes = keypair.to_string().into_bytes();
    let nonce = crypto.random_nonce().await;
    let shared_secret = crypto
        .derive_shared_secret(password_hash.as_bytes(), pepper)
        .await?;
    crypto
        .encrypt_in_place_aead(&mut keypair_bytes, &nonce, &shared_secret, None)
        .await?;

    let user = User {
        username: profile.username,
        keypair_encrypted: keypair_bytes,
        nonce: nonce.bytes().to_vec(),
        dht_key: dht_key.to_string(),
        dob: profile.dob,
        pin_hash: String::from_utf8(security.pin_hash).context("invalid PIN hash in DHT")?,
        terms_accepted: profile.terms_accepted,
        biometrics_enabled: security.biometrics_enabled,
        keypair: Some(keypair.clone()),
    };
    store::ensure_initialized().await?;
    store_user(&user).await?;
    set_session_crypto(&user.username, keypair, dht_secret);
    if remember_me {
        store::store_password_hash(&user.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.username).await?;
    Ok(user)
}
