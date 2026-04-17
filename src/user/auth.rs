use super::{
    User, generate_account_id, load_user, session_crypto::set_session_crypto, store, store_user,
};
use crate::{
    helpers::encryption::{app_pepper, derive_dht_secret_from_hash, hash_password_with_pepper},
    session::epoch::SessionGuard,
    storage::background_errors::report_nonfatal,
    user::validation::{validate_password, validate_username},
};
use anyhow::{Result, bail};
use dioxus::logger::tracing::warn;
use std::{
    str,
    str::FromStr,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
};
use veilid_core::{KeyPair, Nonce, SharedSecret};
use zeroize::{Zeroize, Zeroizing};

/// Outcome of a credential check against the local store.
#[derive(Debug)]
pub enum AuthOutcome {
    /// Credentials valid; keypair decrypted successfully.
    Authenticated(Box<User>),
    /// Password hash did not decrypt the stored keypair.
    Incorrect,
    /// No user record for the given username.
    NotFound,
}

pub(super) enum RememberedSessionEffect {
    Store(Zeroizing<Vec<u8>>),
    Delete,
    Skip,
}

struct PendingLocalAuth {
    username: Arc<str>,
    admission_id: u64,
    remember_effect: RememberedSessionEffect,
}

static PENDING_LOCAL_AUTH: LazyLock<Mutex<Option<PendingLocalAuth>>> =
    LazyLock::new(|| Mutex::new(None));

fn pending_local_auth_slot() -> MutexGuard<'static, Option<PendingLocalAuth>> {
    match PENDING_LOCAL_AUTH.lock() {
        Ok(slot) => slot,
        Err(e) => {
            warn!("pending local auth lock poisoned, recovering");
            e.into_inner()
        }
    }
}

/// Creates a new user: generates a Veilid keypair, encrypts it with the
/// password-derived secret, and stores the result in the table store.
pub async fn signup(username: &str, password: &str) -> Result<User> {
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
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    let keypair = crypto.generate_keypair();
    let dht_secret = derive_dht_secret_from_hash(&password_hash).await?;
    let encrypted_keypair = encrypt_keypair(&keypair, &dht_secret).await?;
    let mut user = User::new(
        username,
        "",
        generate_account_id(&*crypto),
        encrypted_keypair,
        keypair,
    );
    user.runtime.dht_secret = Some(dht_secret);
    match crate::platform::device_id::device_id().await {
        Ok(dev_id) => user.runtime.device_id = Some(dev_id),
        Err(e) => report_nonfatal("user.auth", "Failed to load device ID at signup", e),
    }
    store_user(&user).await?;
    Ok(user)
}

/// Checks whether the given credentials match a stored user.
pub async fn check_credentials(username: &str, password: &str) -> Result<AuthOutcome> {
    map_login_to_outcome(try_login(username, password).await)
}

/// Verifies a password against the local user without mutating remember-me/session state.
pub async fn verify_password(username: &str, password: &str) -> Result<bool> {
    let Some(user) = load_user(username).await? else {
        return Ok(false);
    };
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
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
    if let Some(user) = map_login_to_user_opt(try_login_with_hash(&username, &password_hash).await)?
    {
        touch_last_active(&username).await;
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

/// Builds the deferred remember-me update for a just-verified admission
/// attempt without mutating persistent state yet.
///
/// The wrapped password hash is bound to this install's persistent device key
/// (`oo_device`). Pairing never transfers that wrapped blob across devices.
/// If the app is reinstalled, local device storage is cleared, or Task 13 later
/// rotates that key, remembered sessions on this device become invalid until
/// the user signs in again with their password.
pub(super) async fn build_remembered_session_effect(
    password: &str,
    remember_me: bool,
) -> RememberedSessionEffect {
    if !remember_me {
        return RememberedSessionEffect::Delete;
    }
    match hash_password_with_pepper(password).await {
        Ok(password_hash) => {
            RememberedSessionEffect::Store(Zeroizing::new(password_hash.into_bytes()))
        }
        Err(e) => {
            report_nonfatal("user.auth", "Failed to hash password for remember-me", e);
            RememberedSessionEffect::Skip
        }
    }
}

pub async fn stage_local_auth(user: &mut User, password: &str, remember_me: bool) {
    let admission_id = super::next_admission_id();
    let remember_effect = build_remembered_session_effect(password, remember_me).await;
    user.runtime.admission_id = Some(admission_id);
    let mut slot = pending_local_auth_slot();
    *slot = Some(PendingLocalAuth {
        username: user.username_arc(),
        admission_id,
        remember_effect,
    });
}

pub(super) fn clear_pending_local_auth() {
    let mut slot = pending_local_auth_slot();
    *slot = None;
}

pub(super) async fn apply_pending_local_auth(user: &User, guard: &SessionGuard) {
    if !super::authenticated_admission_matches(user, guard) {
        return;
    }
    let pending = {
        let mut slot = pending_local_auth_slot();
        match slot.as_ref() {
            Some(pending)
                if pending.username.as_ref() == user.username()
                    && Some(pending.admission_id) == user.runtime.admission_id =>
            {
                slot.take()
            }
            _ => None,
        }
    };
    if let Some(PendingLocalAuth {
        remember_effect, ..
    }) = pending
    {
        apply_remembered_session_effect(user, remember_effect, guard).await;
    }
}

pub(super) async fn apply_remembered_session_effect(
    user: &User,
    remember_effect: RememberedSessionEffect,
    guard: &SessionGuard,
) {
    if !super::authenticated_admission_matches(user, guard) {
        return;
    }
    let username = user.username();
    match remember_effect {
        RememberedSessionEffect::Store(password_hash) => {
            if let Err(e) = store::store_password_hash(username, password_hash.as_slice()).await {
                report_nonfatal(
                    "user.auth",
                    "Failed to store password hash for remember-me",
                    e,
                );
            }
        }
        RememberedSessionEffect::Delete => {
            if let Err(e) = store::delete_password_hash(username).await {
                report_nonfatal("user.auth", "Failed to delete password hash", e);
            }
        }
        RememberedSessionEffect::Skip => {}
    }
    if !super::authenticated_admission_matches(user, guard) {
        return;
    }
    touch_last_active(username).await;
}

async fn touch_last_active(username: &str) {
    if let Err(e) = store::store_last_active(username).await {
        report_nonfatal("user.auth", "Failed to store last active", e);
    }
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

pub(super) async fn try_login_with_user_optional(
    user: User,
    username: &str,
    password_hash: &[u8],
    _remember_me: bool,
) -> Result<Option<User>> {
    match do_login(user, password_hash).await {
        Ok(user) => {
            if let (Some(kp), Some(secret)) = (&user.runtime.keypair, &user.runtime.dht_secret) {
                set_session_crypto(username, kp.clone(), secret.clone());
            }
            Ok(Some(user))
        }
        Err(LoginResult::Incorrect | LoginResult::NotFound) => Ok(None),
        Err(LoginResult::Other(err)) => Err(err),
    }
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
    let ciphertext = crypto.encrypt_aead(&plaintext_bytes, &nonce, secret, Some(aad))?;
    plaintext_bytes.zeroize();
    let nonce_bytes: [u8; super::NONCE_LEN] = nonce
        .bytes()
        .as_ref()
        .try_into()
        .map_err(|_| anyhow::anyhow!("nonce length mismatch"))?;
    Ok(super::EncryptedKeypair {
        ciphertext: ciphertext.into(),
        nonce: nonce_bytes,
    })
}

/// Decrypts a keypair from encrypted AEAD data using a password hash.///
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

async fn try_login(username: &str, password: &str) -> std::result::Result<User, LoginResult> {
    let user = load_user(username).await?.ok_or(LoginResult::NotFound)?;
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    do_login(user, password_hash.as_bytes()).await
}

/// Login with a pre-computed password hash (used by remember-me / hydrate flow).
async fn try_login_with_hash(
    username: &str,
    password_hash: &[u8],
) -> std::result::Result<User, LoginResult> {
    let user = load_user(username).await?.ok_or(LoginResult::NotFound)?;
    do_login(user, password_hash).await
}

async fn do_login(mut user: User, password_hash: &[u8]) -> std::result::Result<User, LoginResult> {
    let (keypair, shared_secret) = decrypt_keypair(
        password_hash,
        &user.encrypted_keypair.ciphertext,
        &user.encrypted_keypair.nonce,
    )
    .await
    .map_err(|_| LoginResult::Incorrect)?;

    crypto!(crypto);
    if !crypto
        .validate_keypair(&keypair.key(), &keypair.secret())
        .map_err(|e| LoginResult::Other(e.into()))?
    {
        return Err(LoginResult::Incorrect);
    }

    user.runtime.dht_secret = Some(shared_secret);
    user.runtime.keypair = Some(keypair);
    match crate::platform::device_id::device_id().await {
        Ok(dev_id) => user.runtime.device_id = Some(dev_id),
        Err(e) => report_nonfatal("user.auth", "Failed to load device ID at login", e),
    }
    Ok(user)
}
