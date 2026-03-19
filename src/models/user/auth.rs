use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
};
use crate::helpers::{
    encryption::app_pepper,
    login_signup::{validate_password, validate_username},
};
use anyhow::{Result, bail};
use std::{mem, str, str::FromStr};
use veilid_core::{KeyPair, Nonce, bytes::Bytes};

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
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto
        .hash_password(Bytes::copy_from_slice(password.as_bytes()), pepper.into())
        .await?;
    let keypair = crypto.generate_keypair().await;
    let nonce = crypto.random_nonce().await;
    let dht_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(password_hash.as_bytes()), pepper.into())
        .await?;
    let keypair_encrypted = crypto
        .encrypt_aead(
            Bytes::from(keypair.to_string().into_bytes()),
            &nonce,
            &dht_secret,
            None,
        )
        .await?
        .to_vec();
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
    let password_hash = crypto
        .hash_password(Bytes::copy_from_slice(password.as_bytes()), pepper.into())
        .await?;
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
    let password_hash = crypto
        .hash_password(Bytes::copy_from_slice(password.as_bytes()), pepper.into())
        .await?;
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
    login_with_password_hash(&username, &password_hash, true)
        .await
        .map(Some)
}

/// Clears the remembered session for the given user (password hash + last-active).
pub async fn logout(username: &str) {
    super::session_crypto::clear_session_crypto(username);
    let _ = store::delete_password_hash(username).await;
    let _ = store::clear_last_active().await;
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

/// Decrypts the stored keypair using the password hash and AEAD.
async fn try_login(
    username: &str,
    password_hash: &[u8],
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let Some(mut user) = load_user(username).await? else {
        return Err(LoginResult::NotFound);
    };
    let encrypted = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    crypto!(crypto);
    let pepper = app_pepper()?;
    let shared_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(password_hash), pepper.into())
        .await?;
    let nonce = Nonce::new(nonce_bytes.as_slice());
    let Ok(decrypted) = crypto
        .decrypt_aead(Bytes::from(encrypted), &nonce, &shared_secret, None)
        .await
    else {
        return Err(LoginResult::Incorrect);
    };
    let Ok(keypair_str) = str::from_utf8(&decrypted) else {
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
    set_session_crypto(username, keypair.clone(), shared_secret);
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
