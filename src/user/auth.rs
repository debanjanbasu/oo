use super::{
    User,
    generate_account_id, load_user, mutate_user,
    password::hash_pin,
    require_user,
    session_crypto::{get_session_crypto, set_session_crypto},
    store, store_user,
    sync_ops::enqueue_create_identity,
    {clear_pending, stage_pending, take_pending_if, PendingSlot},
};

use crate::{
    chat::{manager::cancel_all_watches, signal as peer_signal},
    compression::samples::collect_fields,
    helpers::{
        encryption::{app_pepper, derive_dht_secret_from_hash, hash_password_with_pepper},
        store_lock::lock_store,
    },
    models::pending_operation::OpType,
    session::{
        epoch::{self as session_epoch, SessionGuard},
        phase::{self as session_phase, SESSION},
    },
    storage::background_errors::report_nonfatal,
    sync::queue::mark_account_deleted,
    user::validation::{validate_dob, validate_password, validate_pin, validate_username},
    veilid::{core::parse_record_key, store::close_record},
};
use anyhow::{Result, bail};
use dioxus::prelude::ReadableExt;
use std::{
    str,
    str::FromStr,
    sync::{Arc, LazyLock, Mutex},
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

static PENDING_LOCAL_AUTH: PendingSlot<PendingLocalAuth> = LazyLock::new(|| Mutex::new(None));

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

fn map_login_to_outcome(result: std::result::Result<User, LoginResult>) -> Result<AuthOutcome> {
    match result {
        Ok(user) => Ok(AuthOutcome::Authenticated(Box::new(user))),
        Err(LoginResult::NotFound) => Ok(AuthOutcome::NotFound),
        Err(LoginResult::Incorrect) => Ok(AuthOutcome::Incorrect),
        Err(LoginResult::Other(err)) => Err(err),
    }
}

async fn try_login(username: &str, password: &str) -> std::result::Result<User, LoginResult> {
    let user = load_user(username).await?.ok_or(LoginResult::NotFound)?;
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    do_login(user, password_hash.as_bytes()).await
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
    let (password_hash, user) = tokio::join!(
        store::load_password_hash_opt(&username),
        load_user(&username),
    );
    let Some(password_hash) = password_hash? else {
        return Ok(None);
    };

    let login = match user? {
        Some(user) => do_login(user, &password_hash).await,
        None => Err(LoginResult::NotFound),
    };
    match login {
        Ok(user) => {
            touch_last_active(&username).await;
            Ok(Some(user))
        }
        Err(LoginResult::Incorrect | LoginResult::NotFound) => {
            crate::nonfatal!("user.auth", "Failed to delete stale password hash", store::delete_password_hash(&username).await);
            crate::nonfatal!("user.auth", "Failed to clear last active", store::clear_last_active().await);
            Ok(None)
        }
        Err(LoginResult::Other(err)) => Err(err),
    }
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
    stage_pending(
        &PENDING_LOCAL_AUTH,
        "pending local auth",
        PendingLocalAuth {
            username: user.username_arc(),
            admission_id,
            remember_effect,
        },
    );
}

pub(super) fn clear_pending_local_auth() {
    clear_pending(&PENDING_LOCAL_AUTH, "pending local auth");
}

pub(super) async fn apply_pending_local_auth(user: &User, guard: &SessionGuard) {
    if !guard.is_current() {
        return;
    }
    let pending = take_pending_if(&PENDING_LOCAL_AUTH, "pending local auth", |pending| {
        pending.username.as_ref() == user.username()
            && Some(pending.admission_id) == user.runtime.admission_id
    });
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
    if !guard.is_current() {
        return;
    }
    let username = user.username();
    match remember_effect {
        RememberedSessionEffect::Store(password_hash) => {
            crate::nonfatal!("user.auth", "Failed to store password hash for remember-me", store::store_password_hash(username, password_hash.as_slice()).await);
        }
        RememberedSessionEffect::Delete => {
            crate::nonfatal!("user.auth", "Failed to delete password hash", store::delete_password_hash(username).await);
        }
        RememberedSessionEffect::Skip => {}
    }
    if !guard.is_current() {
        return;
    }
    touch_last_active(username).await;
}

async fn touch_last_active(username: &str) {
    crate::nonfatal!("user.auth", "Failed to store last active", store::store_last_active(username).await);
}

/// Clears the remembered session for the given user (password hash + last-active).
pub async fn logout(username: &str) {
    crate::compression::samples::clear_collector();
    super::session_crypto::clear_session_crypto(username);
    // NOTE: Password hash is intentionally NOT deleted here — the background
    // sync queue uses it as a fallback to resolve crypto for pending ops.
    // It is only deleted on explicit account deletion (delete_account).
    crate::nonfatal!("user.auth", "Failed to clear last active on logout", store::clear_last_active().await);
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

// ── Onboarding ─────────────────────────────────────────────────────────

/// Persists onboarding fields (DOB, PIN, terms, biometrics) for an existing user.
/// Also creates the DHT identity record if not yet set.
///
/// This flow is more complex than a simple `mutate_user` call because it
/// conditionally creates the DHT identity and may re-login the user.
pub async fn update_onboarding(
    username: &str,
    dob_yyyymmdd: i32,
    pin: Option<&str>,
    terms_accepted: bool,
    biometrics_enabled: bool,
) -> Result<User> {
    if let Some(p) = pin
        && !validate_pin(p)
    {
        bail!("Invalid PIN");
    }
    if let Some(msg) = validate_dob(dob_yyyymmdd) {
        bail!("{msg}");
    }
    let guard = lock_store(username.as_bytes()).await;
    let mut user = require_user(username).await?;
    if let Some(p) = pin {
        user.security.pin_hash = hash_pin(p).await?;
    } else if user.security.pin_hash.is_empty() {
        bail!("Invalid PIN");
    }
    user.profile.dob = dob_yyyymmdd;
    user.profile.terms_accepted = terms_accepted;
    user.security.biometrics_enabled = biometrics_enabled;

    store_user(&user).await?;
    drop(guard);
    collect_fields(&["username", "dob", "terms_accepted"]);

    // Queue identity creation + profile sync for background processing.
    // No network dependency — always succeeds offline.
    if user.dht_key().is_empty() {
        enqueue_create_identity(&user).await?;
    } else {
        user.enqueue_if_identity(OpType::Profile, Vec::<u8>::new())
            .await?;
    }

    let remembered_hash = match store::load_password_hash_opt(username).await? {
        Some(h) if !h.is_empty() => h,
        _ => {
            if let Some(session) = get_session_crypto(username) {
                if user.runtime.keypair.is_none() {
                    user.runtime.keypair = Some(session.keypair.clone());
                }
                if user.runtime.dht_secret.is_none() {
                    user.runtime.dht_secret = Some(session.dht_secret.clone());
                }
            }
            return Ok(user);
        }
    };

    if let Some(user) =
        try_login_with_user_optional(user, username, &remembered_hash, true).await?
    {
        return Ok(user);
    }

    crate::nonfatal!("user.onboarding", "Failed to clear invalid remembered password hash", store::delete_password_hash(username).await);
    if let Some(session) = get_session_crypto(username) {
        let mut user = require_user(username).await?;
        user.runtime.keypair = Some(session.keypair.clone());
        user.runtime.dht_secret = Some(session.dht_secret.clone());
        return Ok(user);
    }

    bail!("invalid credentials")
}

/// Updates the user's PIN and biometrics preference.
/// Syncs security subkey to DHT in the background.
pub async fn update_security(
    username: &str,
    pin: Option<&str>,
    biometrics_enabled: bool,
) -> Result<User> {
    if let Some(p) = pin
        && !validate_pin(p)
    {
        bail!("Invalid PIN");
    }
    // Pre-hash the PIN outside the lock (CPU-bound Argon2).
    let pin_hash = match pin {
        Some(p) => Some(hash_pin(p).await?),
        None => None,
    };
    let user = mutate_user(username, |user| {
        if let Some(hash) = pin_hash {
            user.security.pin_hash = hash;
        }
        user.security.biometrics_enabled = biometrics_enabled;
        Ok(user.clone())
    })
    .await?;
    collect_fields(&["pin_hash", "biometrics_enabled"]);
    user.enqueue_if_identity(OpType::Security, Vec::<u8>::new())
        .await?;
    Ok(user)
}

/// Updates only the user's biometrics preference without changing PIN hash.
pub async fn update_biometrics(username: &str, biometrics_enabled: bool) -> Result<User> {
    update_security(username, None, biometrics_enabled).await
}

/// Updates the user's date of birth.
/// Syncs profile subkey to DHT in the background or queues if offline.
pub async fn update_dob(username: &str, dob_yyyymmdd: i32) -> Result<()> {
    if let Some(msg) = validate_dob(dob_yyyymmdd) {
        bail!("{msg}");
    }
    let user = mutate_user(username, |user| {
        user.profile.dob = dob_yyyymmdd;
        Ok(user.clone())
    })
    .await?;
    collect_fields(&["username", "dob", "terms_accepted"]);
    user.enqueue_if_identity(OpType::Profile, Vec::<u8>::new())
        .await?;
    Ok(())
}

// ── Crypto orchestration (admit / logout / delete) ─────────────────────

/// Determines the second-factor path for a user.
enum SecondFactor {
    /// No second-factor needed (no PIN/biometrics or still onboarding).
    None,
    /// Biometrics enabled and hardware available — attempt Face ID / Touch ID.
    Biometric,
    /// Fall through to PIN gate.
    Pin,
}

fn classify_second_factor(user: &User) -> SecondFactor {
    let has_pin = user.has_pin();
    let has_bio = user.biometrics_enabled();

    if (!has_pin && !has_bio) || user.needs_onboarding() {
        return SecondFactor::None;
    }
    if has_bio && super::biometric::can_check() {
        return SecondFactor::Biometric;
    }
    SecondFactor::Pin
}

/// Routes a credential-verified user through second-factor (biometric or PIN gate).
/// Also triggers processing of any pending sync operations.
pub async fn admit_user(user: User) {
    let factor = classify_second_factor(&user);

    // A successful password login grants fresh PIN attempts, preventing a
    // permanent lockout loop after prior PIN exhaustion.
    if !matches!(factor, SecondFactor::None) {
        crate::nonfatal!(
            "auth.admit_user",
            "Failed to reset PIN attempts after password auth",
            super::store::clear_pin_attempt_state(user.username()).await
        );
    }

    match factor {
        SecondFactor::None => session_phase::complete_admission(user).await,
        SecondFactor::Pin => session_phase::enter_second_factor(user),
        SecondFactor::Biometric => {
            session_phase::enter_biometric(user.clone());
            if super::biometric::authenticate_async("Verify your identity").await {
                session_phase::complete_admission(user).await;
            } else {
                session_phase::enter_second_factor(user);
            }
        }
    }
}

/// Extracts the username from whichever auth phase is populated.
fn active_username() -> Option<Arc<str>> {
    SESSION.peek().user().map(User::username_arc)
}

/// Extracts both username and account ID from whichever auth phase is populated.
fn active_identity() -> (Option<Arc<str>>, Option<Arc<str>>) {
    SESSION.peek().user().map_or((None, None), |u| {
        (Some(u.username_arc()), Some(u.account_id_arc()))
    })
}

/// Logs out the current user: bumps epoch to cancel in-flight sync,
/// cancels DHT watches, releases routes, removes the remembered
/// session, then clears all global signals.
pub async fn log_out() {
    let username = active_username();
    session_epoch::advance_epoch();
    cancel_all_watches().await;
    peer_signal::release_local_route().await;
    peer_signal::clear_route_cache().await;
    if let Some(ref name) = username {
        super::logout(name).await;
    }
    session_phase::clear_session();
}

/// Permanently deletes the current user's account and all local data.
/// Bumps epoch to cancel in-flight sync, installs a deleted-account queue
/// tombstone so already-loaded ops cannot dispatch after local wipe, closes
/// the identity DHT record, cancels DHT watches, deletes local data, then
/// clears global signals.
pub async fn delete_current_account() {
    let (username, account_id) = active_identity();
    let dht_key = SESSION.peek().user().map(User::dht_key_arc);
    session_epoch::advance_epoch();
    if let Some(ref aid) = account_id {
        mark_account_deleted(aid);
    }
    cancel_all_watches().await;
    peer_signal::release_local_route().await;
    peer_signal::clear_route_cache().await;
    if let Some(ref key_str) = dht_key
        && let Ok(key) = parse_record_key(key_str)
        && let Err(e) = close_record(&key).await
    {
        report_nonfatal("user.crypto", "Failed to close identity DHT record", e);
    }
    if let (Some(ref name), Some(ref aid)) = (username, account_id) {
        super::delete_account(name, aid).await;
    }
    session_phase::clear_session();
}
