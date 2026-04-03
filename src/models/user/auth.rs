use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
};
use crate::helpers::{
    encryption::{app_pepper, derive_dht_secret_from_password, hash_password_with_pepper},
    login_signup::{validate_password, validate_username},
};
use anyhow::{Result, bail};
use dioxus::logger::tracing::warn;
use std::{str, str::FromStr, sync::Arc};
use veilid_core::{KeyPair, Nonce, SharedSecret, bytes::Bytes};
use zeroize::Zeroize;

use super::User;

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

/// Creates a new user: generates a Veilid keypair, encrypts it with the
/// password-derived secret, and stores the result in the table store.
pub async fn signup(username: &str, password: &str, remember_me: bool) -> Result<User> {
    if !validate_username(username) {
        bail!("Invalid username");
    }
    if !validate_password(password) {
        bail!("Invalid password");
    }
    if load_user(username).await?.is_some() {
        bail!("User already exists");
    }
    let password_hash = hash_password_with_pepper(password).await?;
    crypto!(crypto);
    let keypair = crypto.generate_keypair().await;
    let nonce = crypto.random_nonce().await;
    let dht_secret = derive_dht_secret_from_password(password).await?;
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let keypair_encrypted = crypto
        .encrypt_aead(
            Bytes::copy_from_slice(&plaintext_bytes),
            &nonce,
            &dht_secret,
            None,
        )
        .await?
        .to_vec();
    plaintext_bytes.zeroize();
    let user = User {
        username: username.into(),
        keypair_encrypted: keypair_encrypted.into(),
        nonce: nonce.bytes(),
        dht_key: Arc::from(""),
        dob: 0,
        pin_hash: String::new(),
        terms_accepted: false,
        biometrics_enabled: false,
        keypair: Some(keypair.clone()),
        sync_pointers: None,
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
    let password_hash = hash_password_with_pepper(password).await?;
    match try_login(username, password_hash.as_bytes(), Some(remember_me)).await {
        Ok(user) => Ok((CredentialCheck::Success, Some(user))),
        Err(LoginResult::NotFound) => Ok((CredentialCheck::NotFound, None)),
        Err(LoginResult::Incorrect) => Ok((CredentialCheck::Incorrect, None)),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

/// Verifies a password against the local user without mutating remember-me/session state.
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    let password_hash = hash_password_with_pepper(password).await?;
    match try_login(username, password_hash.as_bytes(), None).await {
        Ok(_) => Ok(true),
        Err(LoginResult::NotFound | LoginResult::Incorrect) => Ok(false),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

/// Attempts to auto-login a remembered user by loading a stored password hash.
pub async fn hydrate_remembered_user() -> Result<Option<User>> {
    let Some(username) = store::load_last_active().await? else {
        return Ok(None);
    };
    let Some(password_hash) = store::load_password_hash_opt(&username).await? else {
        return Ok(None);
    };
    match login_with_password_hash(&username, &password_hash, true).await {
        Ok(user) => Ok(Some(user)),
        Err(e) => {
            warn!("Remembered-user hydration failed for {username}, clearing stale session: {e}");
            // Bug #16: clear bad remembered state so we don't retry on every startup
            if let Err(clear_err) = store::delete_password_hash(&username).await {
                warn!("Failed to clear stale password hash: {clear_err}");
            }
            if let Err(clear_err) = store::clear_last_active().await {
                warn!("Failed to clear stale last active: {clear_err}");
            }
            Ok(None)
        }
    }
}

/// Clears the remembered session for the given user (password hash + last-active).
pub async fn logout(username: &str) {
    super::session_crypto::clear_session_crypto(username);
    if let Err(e) = store::delete_password_hash(username).await {
        warn!("Failed to delete password hash on logout: {e}");
    }
    if let Err(e) = store::clear_last_active().await {
        warn!("Failed to clear last active on logout: {e}");
    }
}

/// Permanently deletes all local data for a user and attempts to close DHT records.
///
/// This does NOT delete DHT records from the network (they are immutable once published).
/// It removes all local table store entries and clears session crypto.
pub async fn delete_account(username: &str) {
    // Clear session crypto (with zeroization via Drop)
    super::session_crypto::clear_all_sessions();

    // Delete all local table store data
    store::delete_all_user_data(username).await;
}

pub(super) async fn login_with_password_hash(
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

/// Decrypts a keypair from encrypted AEAD data using a password hash.
///
/// Shared helper used by login, password change, and pairing flows.
pub(super) async fn decrypt_keypair(
    password_hash: &[u8],
    encrypted: &Bytes,
    nonce_bytes: &[u8],
) -> Result<(KeyPair, SharedSecret)> {
    crypto!(crypto);
    let pepper = app_pepper()?;
    let shared_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(password_hash), pepper.into())
        .await?;
    let nonce = Nonce::new(nonce_bytes);
    let mut decrypted = crypto
        .decrypt_aead(encrypted.clone(), &nonce, &shared_secret, None)
        .await
        .map_err(|_| anyhow::anyhow!("decryption failed"))?
        .to_vec();
    let result = KeyPair::from_str(str::from_utf8(&decrypted)?);
    decrypted.zeroize();
    Ok((result?, shared_secret))
}

/// Decrypts the stored keypair using the password hash and AEAD.
async fn try_login(
    username: &str,
    password_hash: &[u8],
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let mut user = load_user(username).await?
        .ok_or(LoginResult::NotFound)?;

    let encrypted = user.keypair_encrypted.clone();
    let nonce_bytes = user.nonce.clone();
    crypto!(crypto);

    let (keypair, shared_secret) = decrypt_keypair(password_hash, &encrypted, &nonce_bytes)
        .await
        .map_err(|_| LoginResult::Incorrect)?;

    if !crypto
        .validate_keypair(&keypair.key(), &keypair.secret())
        .await?
    {
        return Err(LoginResult::Incorrect);
    }

    set_session_crypto(username, keypair.clone(), shared_secret);
    if let Some(remember_me) = remember_me {
        if remember_me {
            store::store_password_hash(username, password_hash).await?;
        } else {
            let _ = store::delete_password_hash(username).await;
        }
        let _ = store::store_last_active(username).await;
    }
    user.keypair = Some(keypair);
    Ok(user)
}
