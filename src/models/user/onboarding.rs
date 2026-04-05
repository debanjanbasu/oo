use super::{
    User, auth,
    require_user,
    password::hash_pin,
    session_crypto::get_session_crypto,
    store, store_user,
    sync::enqueue_create_identity,
};
use crate::{
    compression::samples::collect_fields,
    helpers::{post_register::validate_pin, user_ctx::UserCtx},
    models::pending_operation::OpType,
};
use anyhow::{Result, bail};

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
    let mut user = require_user(username).await?;
    if !pin.is_empty() {
        user.security.pin_hash = hash_pin(pin).await?;
    } else if user.security.pin_hash.is_empty() {
        bail!("Invalid PIN");
    }
    user.profile.dob = dob_yyyymmdd;
    user.profile.terms_accepted = terms_accepted;
    user.security.biometrics_enabled = biometrics_enabled;

    store_user(&user).await?;
    collect_fields(&["username", "dob", "terms_accepted"]);

    // Queue identity creation + profile sync for background processing.
    // No network dependency — always succeeds offline.
    if user.dht_key().is_empty() {
        enqueue_create_identity(&user).await?;
    } else {
        UserCtx::from_user(&user).enqueue_if_identity(OpType::Profile, Vec::<u8>::new()).await?;
    }

    let password_hash = match store::load_password_hash_opt(username).await? {
        Some(h) if !h.is_empty() => h,
    _ => {
        if user.runtime.keypair.is_none() {
            user.runtime.keypair = get_session_crypto(username).map(|s| s.keypair.clone());
        }
        return Ok(user);
    }
    };

    auth::try_login_with_user(user, username, &password_hash, true).await
}

/// Updates the user's PIN and biometrics preference.
/// Syncs security subkey to DHT in the background.
pub async fn update_security(username: &str, pin: &str, biometrics_enabled: bool) -> Result<User> {
    if !pin.is_empty() && !validate_pin(pin) {
        bail!("Invalid PIN");
    }
    let mut user = require_user(username).await?;
    if !pin.is_empty() {
        user.security.pin_hash = hash_pin(pin).await?;
    }
    user.security.biometrics_enabled = biometrics_enabled;
    store_user(&user).await?;
    collect_fields(&["pin_hash", "biometrics_enabled"]);
    UserCtx::from_user(&user).enqueue_if_identity(OpType::Security, Vec::<u8>::new()).await?;
    Ok(user)
}

/// Updates only the user's biometrics preference without changing PIN hash.
pub async fn update_biometrics(username: &str, biometrics_enabled: bool) -> Result<User> {
    update_security(username, "", biometrics_enabled).await
}

/// Updates the user's date of birth.
/// Syncs profile subkey to DHT in the background or queues if offline.
pub async fn update_dob(username: &str, dob_yyyymmdd: i32) -> Result<()> {
    let mut user = require_user(username).await?;
    user.profile.dob = dob_yyyymmdd;
    store_user(&user).await?;
    collect_fields(&["username", "dob", "terms_accepted"]);
    UserCtx::from_user(&user).enqueue_if_identity(OpType::Profile, Vec::<u8>::new()).await?;
    Ok(())
}
