use super::{
    User, auth, mutate_user, password::hash_pin, require_user, session_crypto::get_session_crypto,
    store, store_user, sync_bridge::enqueue_create_identity,
};
use crate::{
    compression::samples::collect_fields,
    helpers::store_lock::lock_store,
    helpers::sync::background_errors::report_nonfatal,
    models::pending_operation::OpType,
    user::validation::{validate_dob, validate_pin},
};
use anyhow::{Result, bail};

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
        auth::try_login_with_user_optional(user, username, &remembered_hash, true).await?
    {
        return Ok(user);
    }

    if let Err(e) = store::delete_password_hash(username).await {
        report_nonfatal(
            "user.onboarding",
            "Failed to clear invalid remembered password hash",
            e,
        );
    }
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
