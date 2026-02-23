//! User model, credential management, and keypair encryption/decryption.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use crate::{
    helpers::{
        capnp::{pack, unpack},
        encryption::app_pepper,
    },
    models::generated::user_capnp,
    veilid::table_store,
    veilid::veilid_core::get_veilid_api,
};
use anyhow::{Context, Result, bail};
use std::{mem, str::FromStr};
use veilid_core::{KeyPair, Nonce, VALID_CRYPTO_KINDS, VeilidAPIError};

/// Internal helpers for reading/writing user rows in Veilid's table store.
mod store {
    use super::{get_veilid_api, table_store};
    use anyhow::Result;

    const USER_TABLE: &str = "oo_users";
    const USER_TABLE_COLS: u32 = 2;
    const COL_USER: u32 = 0;
    const COL_PASSWORD_HASH: u32 = 1;

    const fn key(username: &str) -> &[u8] {
        username.as_bytes()
    }

    pub async fn ensure_initialized() {
        let _ = get_veilid_api().await;
    }

    pub async fn load_user_bytes_opt(username: &str) -> Result<Option<Vec<u8>>> {
        table_store::load_opt(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username)).await
    }

    pub async fn store_user_bytes(username: &str, bytes: &[u8]) -> Result<()> {
        table_store::store(USER_TABLE, USER_TABLE_COLS, COL_USER, key(username), bytes).await
    }

    pub async fn first_remembered_username() -> Result<Option<String>> {
        let keys = table_store::keys(USER_TABLE, USER_TABLE_COLS, COL_PASSWORD_HASH).await?;
        let Some(username_bytes) = keys.first() else {
            return Ok(None);
        };
        Ok(Some(String::from_utf8(username_bytes.clone())?))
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
    dob: i64,
    pin: String,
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
    pub const fn terms_accepted(&self) -> bool {
        self.terms_accepted
    }
    #[must_use]
    pub fn dob_yyyymmdd(&self) -> i32 {
        i32::try_from(self.dob).unwrap_or_default()
    }
    #[must_use]
    pub fn pin(&self) -> &str {
        &self.pin
    }
    #[must_use]
    pub const fn biometrics_enabled(&self) -> bool {
        self.biometrics_enabled
    }
    /// Returns `true` if the user still needs to complete post-registration steps.
    #[must_use]
    pub const fn needs_onboarding(&self) -> bool {
        !self.terms_accepted || self.pin.is_empty() || self.dob == 0
    }

    fn to_packed_capnp(&self) -> Result<Vec<u8>> {
        pack::<user_capnp::User>(|mut root| {
            root.username().set_str(&self.username);
            let mut key_pair = root.key_pair().init();
            key_pair.ciphertext().set_slice(&self.keypair_encrypted);
            key_pair.nonce().set_slice(&self.nonce);
            root.dht_key().set_str(&self.dht_key);
            root.dob().set(self.dob);
            root.pin().set_str(&self.pin);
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
                pin: root.pin().get().as_str()?.to_string(),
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

/// Internal error type distinguishing "wrong password" from other failures.
enum LoginAttemptError {
    Incorrect,
    Other(anyhow::Error),
}

impl From<anyhow::Error> for LoginAttemptError {
    fn from(value: anyhow::Error) -> Self {
        Self::Other(value)
    }
}

impl From<VeilidAPIError> for LoginAttemptError {
    fn from(value: VeilidAPIError) -> Self {
        Self::Other(anyhow::Error::new(value))
    }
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

/// Attempts to auto-login a remembered user by loading a stored password hash.
pub async fn hydrate_remembered_user() -> Result<Option<User>> {
    store::ensure_initialized().await;
    let Some(username) = store::first_remembered_username().await? else {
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
    if load_user_opt(username).await?.is_some() {
        bail!("User already exists");
    }
    let api = get_veilid_api().await?;
    let crypto_api = api.crypto()?;
    let crypto = crypto_api
        .get_async(VALID_CRYPTO_KINDS[0])
        .context("no supported crypto kind")?;
    let pepper = app_pepper()?;

    // Hash the password with the app pepper (Argon2 under the hood).
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;

    // Generate a fresh keypair; keep the plaintext for the returned User.
    let keypair = crypto.generate_keypair().await;
    let mut keypair_encrypted = keypair.to_string().into_bytes();
    let nonce = crypto.random_nonce().await;

    // Derive a symmetric secret from the password hash + pepper for AEAD encryption.
    let shared_secret = crypto
        .derive_shared_secret(password_hash.as_bytes(), pepper)
        .await?;
    crypto
        .encrypt_in_place_aead(&mut keypair_encrypted, &nonce, &shared_secret, None)
        .await?;
    let user = User {
        username: username.to_string(),
        keypair_encrypted,
        nonce: nonce.bytes().to_vec(),
        dht_key: String::new(),
        dob: 0,
        pin: String::new(),
        terms_accepted: false,
        biometrics_enabled: false,
        keypair: Some(keypair),
    };
    store_user(&user).await?;
    if remember_me {
        store::store_password_hash(username, password_hash.as_bytes()).await?;
    }
    Ok(user)
}

/// Checks whether the given credentials match a stored user.
pub async fn check_credentials(
    username: &str,
    password: &str,
    remember_me: bool,
) -> Result<(CredentialCheck, Option<User>)> {
    if load_user_opt(username).await?.is_none() {
        return Ok((CredentialCheck::NotFound, None));
    }
    let api = get_veilid_api().await?;
    let crypto_api = api.crypto()?;
    let crypto = crypto_api
        .get_async(VALID_CRYPTO_KINDS[0])
        .context("no supported crypto kind")?;
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    match try_login_with_password_hash(username, password_hash.as_bytes(), remember_me).await {
        Ok(user) => Ok((CredentialCheck::Success, Some(user))),
        Err(LoginAttemptError::Incorrect) => Ok((CredentialCheck::Incorrect, None)),
        Err(LoginAttemptError::Other(err)) => Err(err),
    }
}

/// Persists onboarding fields (DOB, PIN, terms, biometrics) for an existing user.
pub async fn update_onboarding(
    username: &str,
    dob_yyyymmdd: i32,
    pin: String,
    terms_accepted: bool,
    biometrics_enabled: bool,
) -> Result<User> {
    store::ensure_initialized().await;
    let mut user = load_user_opt(username).await?.context("user not found")?;
    user.dob = i64::from(dob_yyyymmdd);
    user.pin = pin;
    user.terms_accepted = terms_accepted;
    user.biometrics_enabled = biometrics_enabled;
    store_user(&user).await?;
    let Some(password_hash) = store::load_password_hash_opt(username).await? else {
        return Ok(user);
    };
    if password_hash.is_empty() {
        return Ok(user);
    }
    login_with_password_hash(username, &password_hash, true).await
}

async fn login_with_password_hash(
    username: &str,
    password_hash: &[u8],
    remember_me: bool,
) -> Result<User> {
    try_login_with_password_hash(username, password_hash, remember_me)
        .await
        .map_err(|err| match err {
            LoginAttemptError::Incorrect => anyhow::anyhow!("invalid credentials"),
            LoginAttemptError::Other(err) => err,
        })
}

/// Decrypts the stored keypair using the password hash and AEAD.
///
/// Flow: load user → derive shared secret from password hash + pepper →
/// AEAD-decrypt the keypair ciphertext → validate the keypair → return user.
async fn try_login_with_password_hash(
    username: &str,
    password_hash: &[u8],
    remember_me: bool,
) -> std::result::Result<User, LoginAttemptError> {
    let mut user = load_user_opt(username).await?.context("user not found")?;
    // Take ownership of encrypted bytes so User struct is clean for the caller.
    let mut encrypted = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    let api = get_veilid_api().await?;
    let crypto_api = api.crypto()?;
    let crypto = crypto_api
        .get_async(VALID_CRYPTO_KINDS[0])
        .context("no supported crypto kind")?;
    let pepper = app_pepper()?;
    let shared_secret = crypto.derive_shared_secret(password_hash, pepper).await?;
    let nonce = Nonce::new(nonce_bytes.as_slice());
    // AEAD decryption: if it fails, the password was wrong.
    if crypto
        .decrypt_in_place_aead(&mut encrypted, &nonce, &shared_secret, None)
        .await
        .is_err()
    {
        return Err(LoginAttemptError::Incorrect);
    }
    let Ok(keypair_str) = std::str::from_utf8(&encrypted) else {
        return Err(LoginAttemptError::Incorrect);
    };
    let Ok(keypair) = KeyPair::from_str(keypair_str) else {
        return Err(LoginAttemptError::Incorrect);
    };
    if !crypto
        .validate_keypair(&keypair.key(), &keypair.secret())
        .await?
    {
        return Err(LoginAttemptError::Incorrect);
    }
    if remember_me {
        let _ = store::store_password_hash(username, password_hash).await;
    } else {
        let _ = store::delete_password_hash(username).await;
    }
    user.keypair = Some(keypair);
    Ok(user)
}
