use super::{
    auth::login_with_password_hash,
    load_user, store, store_user,
    password::hash_pin,
    session_crypto::get_session_crypto,
    sync::{dht_secret_for_username, queue_or_sync_profile, queue_or_sync_security},
    User,
};
use crate::{
    helpers::post_register::validate_pin,
    models::app_state::AppState,
    veilid::dht_sync,
};
use anyhow::{Context, Result, bail};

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
    let mut user = load_user(username).await?.context("user not found")?;
    if !pin.is_empty() {
        user.pin_hash = hash_pin(pin).await?;
    } else if user.pin_hash.is_empty() {
        bail!("Invalid PIN");
    }
    user.dob = dob_yyyymmdd;
    user.terms_accepted = terms_accepted;
    user.biometrics_enabled = biometrics_enabled;

    // Create DHT identity record on first onboarding completion
    let default_app_state = AppState::default();
    if user.dht_key.is_empty()
        && let Some(secret) = dht_secret_for_username(username).await
        && let Ok(key) =
            dht_sync::create_identity_record(&user, &default_app_state, &secret).await
    {
        // Spawn directory entry creation as background task - not critical for immediate use
        let username = user.username().to_string();
        let identity_key = key.clone();
        dioxus::prelude::spawn(async move {
            let _ = dht_sync::create_directory_entry(&username, &identity_key).await;
        });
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
    let mut user = load_user(username).await?.context("user not found")?;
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
    let mut user = load_user(username).await?.context("user not found")?;
    user.dob = dob_yyyymmdd;
    store_user(&user).await?;
    queue_or_sync_profile(&user).await;
    Ok(())
}
