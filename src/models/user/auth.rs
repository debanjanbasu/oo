use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
    EncryptedKeypair, User, UserIdentity, UserProfile, UserRuntime, UserSecurity,
};
use crate::helpers::{
    encryption::{app_pepper, derive_dht_secret_from_password, hash_password_with_pepper},
    login_signup::{validate_password, validate_username},
    sync::background_errors::report_nonfatal,
};
use anyhow::{Result, bail};
use std::{str, str::FromStr, sync::Arc};
use veilid_core::{KeyPair, Nonce, SharedSecret};
use zeroize::{Zeroize, Zeroizing};

/// Outcome of a credential check against the local store.
#[derive(Clone, Debug)]
pub enum AuthOutcome {
    /// Credentials valid; keypair decrypted successfully.
    Authenticated(Box<User>),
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
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    crypto!(crypto);
    let keypair = crypto.generate_keypair();
    let nonce = crypto.random_nonce();
    let dht_secret = derive_dht_secret_from_password(password).await?;
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let keypair_encrypted = crypto
        .encrypt_aead(&plaintext_bytes, &nonce, &dht_secret, None)?;
    plaintext_bytes.zeroize();
    let user = User {
        identity: UserIdentity {
            username: username.into(),
            dht_key: Arc::from(""),
            account_id: super::generate_account_id(&*crypto).into(),
        },
        encrypted_keypair: EncryptedKeypair {
            ciphertext: keypair_encrypted.into(),
            nonce: nonce.bytes(),
        },
        profile: UserProfile::default(),
        security: UserSecurity::default(),
        runtime: UserRuntime {
            keypair: Some(keypair.clone()),
            sync_pointers: None,
        },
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
) -> Result<AuthOutcome> {
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    map_login_to_outcome(try_login(username, password_hash.as_bytes(), Some(remember_me)).await)
}

/// Verifies a password against the local user without mutating remember-me/session state.
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    map_login_to_bool(try_login(username, password_hash.as_bytes(), None).await)
}

/// Attempts to auto-login a remembered user by loading a stored password hash.
pub async fn hydrate_remembered_user() -> Result<Option<User>> {
    let Some(username) = store::load_last_active().await? else {
        return Ok(None);
    };
    let Some(password_hash) = store::load_password_hash_opt(&username).await? else {
        return Ok(None);
    };
    if let Some(user) = map_login_to_user_opt(try_login(&username, &password_hash, Some(true)).await)? {
        return Ok(Some(user));
    }
    if let Err(e) = store::delete_password_hash(&username).await {
        report_nonfatal("user.auth", "Failed to delete stale password hash", e);
    }
    if let Err(e) = store::clear_last_active().await {
        report_nonfatal("user.auth", "Failed to clear last active", e);
    }
    Ok(None)
}

/// Clears the remembered session for the given user (password hash + last-active).
pub async fn logout(username: &str) {
    crate::compression::samples::clear_collector();
    super::session_crypto::clear_session_crypto(username);
    if let Err(e) = store::delete_password_hash(username).await {
        report_nonfatal("user.auth", "Failed to delete password hash on logout", e);
    }
    if let Err(e) = store::clear_last_active().await {
        report_nonfatal("user.auth", "Failed to clear last active on logout", e);
    }
}

/// Permanently deletes all local data for a user and attempts to close DHT records.
///
/// This does NOT delete DHT records from the network (they are immutable once published).
/// It removes all local table store entries and clears session crypto.
pub async fn delete_account(username: &str, account_id: &str) {
    crate::compression::samples::clear_collector();
    // Clear session crypto (with zeroization via Drop)
    super::session_crypto::clear_all_sessions();

    // Delete all local table store data
    store::delete_all_user_data(username, account_id).await;
}

/// Login with an already-loaded user — skips the `TableDB` round-trip.
pub(super) async fn try_login_with_user(
    user: User,
    username: &str,
    password_hash: &[u8],
    remember_me: bool,
) -> Result<User> {
    do_login(user, username, password_hash, Some(remember_me))
        .await
        .map_err(|err| match err {
            LoginResult::Incorrect | LoginResult::NotFound => {
                anyhow::anyhow!("invalid credentials")
            }
            LoginResult::Other(err) => err,
        })
}

/// Internal error type for login attempts.
#[derive(Debug, thiserror::Error)]
enum LoginResult {
    #[error("user not found")]
    NotFound,
    #[error("incorrect credentials")]
    Incorrect,
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

fn map_login_to_user_opt(result: std::result::Result<User, LoginResult>) -> Result<Option<User>> {
    match result {
        Ok(user) => Ok(Some(user)),
        Err(LoginResult::NotFound | LoginResult::Incorrect) => Ok(None),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

fn map_login_to_outcome(result: std::result::Result<User, LoginResult>) -> Result<AuthOutcome> {
    match result {
        Ok(user) => Ok(AuthOutcome::Authenticated(Box::new(user))),
        Err(LoginResult::NotFound) => Ok(AuthOutcome::NotFound),
        Err(LoginResult::Incorrect) => Ok(AuthOutcome::Incorrect),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

fn map_login_to_bool(result: std::result::Result<User, LoginResult>) -> Result<bool> {
    map_login_to_user_opt(result).map(|user| user.is_some())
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
    encrypted: &[u8],
    nonce_bytes: &[u8],
) -> Result<(KeyPair, SharedSecret)> {
    crypto!(crypto);
    let pepper = app_pepper()?;
    let shared_secret = crypto.derive_shared_secret(password_hash, pepper)?;
    let nonce = Nonce::new(nonce_bytes);
    let mut decrypted = crypto
        .decrypt_aead(encrypted, &nonce, &shared_secret, None)
        .map_err(|_| anyhow::anyhow!("decryption failed"))?;
    let result = KeyPair::from_str(str::from_utf8(&decrypted)?);
    decrypted.zeroize();
    Ok((result?, shared_secret))
}

async fn try_login(
    username: &str,
    password_hash: &[u8],
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let user = load_user(username).await?
        .ok_or(LoginResult::NotFound)?;
    do_login(user, username, password_hash, remember_me).await
}

async fn do_login(
    mut user: User,
    username: &str,
    password_hash: &[u8],
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let (keypair, shared_secret) = decrypt_keypair(
        password_hash,
        &user.encrypted_keypair.ciphertext,
        &user.encrypted_keypair.nonce,
    )
    .await
    .map_err(|_| LoginResult::Incorrect)?;

    crypto!(crypto);
    if !crypto.validate_keypair(&keypair.key(), &keypair.secret())? {
        return Err(LoginResult::Incorrect);
    }

    set_session_crypto(username, keypair.clone(), shared_secret);
    if let Some(remember_me) = remember_me {
        if remember_me {
            store::store_password_hash(username, password_hash).await?;
        } else if let Err(e) = store::delete_password_hash(username).await {
            report_nonfatal("user.auth", "Failed to delete password hash", e);
        }
        if let Err(e) = store::store_last_active(username).await {
            report_nonfatal("user.auth", "Failed to store last active", e);
        }
    }
    user.runtime.keypair = Some(keypair);
    Ok(user)
}
