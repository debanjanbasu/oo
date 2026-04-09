use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
    User, generate_account_id,
};
use crate::{
    helpers::{
        encryption::{
            app_pepper, derive_dht_secret_from_password, hash_password_with_salt,
        },
        sync::background_errors::report_nonfatal,
    },
    user::validation::{validate_password, validate_username},
};
use anyhow::{Result, bail};
use std::{str, str::FromStr};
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
    crypto!(crypto);
    let salt: Vec<u8> = crypto.random_nonce().bytes().as_ref().to_vec();
    let password_hash = Zeroizing::new(hash_password_with_salt(password, &salt).await?);
    let keypair = crypto.generate_keypair();
    let dht_secret = derive_dht_secret_from_password(password).await?;
    let encrypted_keypair = encrypt_keypair(&keypair, &dht_secret).await?;
    let user = User::new(username, "", generate_account_id(&*crypto), encrypted_keypair, keypair.clone(), salt);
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
    map_login_to_outcome(try_login(username, password, Some(remember_me)).await)
}

/// Verifies a password against the local user without mutating remember-me/session state.
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    let Some(user) = load_user(username).await? else {
        return Ok(false);
    };
    let password_hash = Zeroizing::new(hash_for_user(password, &user).await?);
    let result = decrypt_keypair(
        password_hash.as_bytes(),
        &user.encrypted_keypair.ciphertext,
        &user.encrypted_keypair.nonce,
    )
    .await;
    Ok(result.is_ok())
}

/// Attempts to auto-login a remembered user by loading a stored password hash.
pub async fn hydrate_remembered_user() -> Result<Option<User>> {
    let Some(username) = store::load_last_active().await? else {
        return Ok(None);
    };
    let Some(password_hash) = store::load_password_hash_opt(&username).await? else {
        return Ok(None);
    };
    if let Some(user) = map_login_to_user_opt(try_login_with_hash(&username, &password_hash, Some(true)).await)? {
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
    // NOTE: Password hash is intentionally NOT deleted here — the background
    // sync queue uses it as a fallback to resolve crypto for pending ops.
    // It is only deleted on explicit account deletion (delete_account).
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
///
/// Installs session crypto immediately because the caller is already
/// authenticated (e.g. onboarding flow) and does not go through second-factor.
pub(super) async fn try_login_with_user(
    user: User,
    username: &str,
    password_hash: &[u8],
    remember_me: bool,
) -> Result<User> {
    let user = do_login(user, username, password_hash, Some(remember_me))
        .await
        .map_err(|err| match err {
            LoginResult::Incorrect | LoginResult::NotFound => {
                anyhow::anyhow!("invalid credentials")
            }
            LoginResult::Other(err) => err,
        })?;
    if let (Some(kp), Some(secret)) = (&user.runtime.keypair, &user.runtime.dht_secret) {
        set_session_crypto(username, kp.clone(), secret.clone());
    }
    Ok(user)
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

/// Encrypts a Veilid keypair with AEAD using a DHT secret.
///
/// Shared helper used by signup, pairing, and password change flows.
/// Returns the encrypted keypair blob ready for storage.
pub(super) async fn encrypt_keypair(
    keypair: &KeyPair,
    secret: &SharedSecret,
) -> Result<super::EncryptedKeypair> {
    crypto!(crypto);
    let nonce = crypto.random_nonce();
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let aad = b"oo:keypair:v1";
    let ciphertext = crypto
        .encrypt_aead(&plaintext_bytes, &nonce, secret, Some(aad))?;
    plaintext_bytes.zeroize();
    let nonce_bytes: [u8; super::NONCE_LEN] = nonce.bytes().as_ref()
        .try_into()
        .map_err(|_| anyhow::anyhow!("nonce length mismatch"))?;
    Ok(super::EncryptedKeypair {
        ciphertext: ciphertext.into(),
        nonce: nonce_bytes,
    })
}

/// Hash password using the user's per-account salt.
pub(super) async fn hash_for_user(password: &str, user: &User) -> Result<String> {
    if user.identity.salt.is_empty() {
        bail!("missing user salt");
    }
    hash_password_with_salt(password, &user.identity.salt).await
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
    let aad = b"oo:keypair:v1";
    let mut decrypted = crypto
        .decrypt_aead(encrypted, &nonce, &shared_secret, Some(aad))
        .map_err(|_| anyhow::anyhow!("decryption failed"))?;
    let result = KeyPair::from_str(str::from_utf8(&decrypted)?);
    decrypted.zeroize();
    Ok((result?, shared_secret))
}

async fn try_login(
    username: &str,
    password: &str,
    remember_me: Option<bool>,
) -> std::result::Result<User, LoginResult> {
    let user = load_user(username).await?
        .ok_or(LoginResult::NotFound)?;
    let password_hash = Zeroizing::new(hash_for_user(password, &user).await?);
    do_login(user, username, password_hash.as_bytes(), remember_me).await
}

/// Login with a pre-computed password hash (used by remember-me / hydrate flow).
async fn try_login_with_hash(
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
    if !crypto.validate_keypair(&keypair.key(), &keypair.secret())
        .map_err(|e| LoginResult::Other(e.into()))? {
        return Err(LoginResult::Incorrect);
    }

    user.runtime.dht_secret = Some(shared_secret);
    if let Some(remember_me) = remember_me {
        if remember_me {
            if let Err(e) = store::store_password_hash(username, password_hash).await {
                report_nonfatal("user.auth", "Failed to store password hash for remember-me", e);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hash_for_user_rejects_empty_salt() {
        let user = User::default();
        let result = hash_for_user("correct horse battery staple", &user).await;
        assert!(result.is_err());
        if let Err(err) = result {
            assert!(err.to_string().contains("missing user salt"));
        }
    }
}
