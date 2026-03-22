use super::{
    User,
    auth::login_with_password_hash,
    load_user,
    password::hash_pin,
    session_crypto::get_session_crypto,
    store, store_user,
    sync::{dht_secret_for_username, enqueue_user_sync},
};
use crate::{
    helpers::post_register::validate_pin,
    helpers::spawn,
    models::{app_state::AppState, pending_operation::OpType},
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
        && let Ok(key) = dht_sync::create_identity_record(&user, &default_app_state, &secret).await
    {
        // Spawn directory entry creation as background task - not critical for immediate use
        let username_clone = user.username().to_string();
        let identity_key = key.clone();
        spawn(async move {
            let _ = dht_sync::create_directory_entry(&username_clone, &identity_key).await;
        });
        user.dht_key = key.to_string();
    }

    store_user(&user).await?;
    let _ = crate::veilid::sample_collector::collect_structured(
        crate::veilid::pattern_extractor::extract_structured_pattern(&[
            "username",
            "dob",
            "terms_accepted",
        ]),
    );
    enqueue_user_sync(&user, OpType::Profile).await;

    let password_hash = match store::load_password_hash_opt(username).await? {
        Some(h) if !h.is_empty() => h,
        _ => {
            if user.keypair.is_none() {
                user.keypair = get_session_crypto(username).map(|s| s.keypair);
            }
            return Ok(user);
        }
    };

    login_with_password_hash(username, &password_hash, true).await
}

/// Updates the user's PIN and biometrics preference.
/// Syncs security subkey to DHT in the background.
pub async fn update_security(username: &str, pin: &str, biometrics_enabled: bool) -> Result<User> {
    if !pin.is_empty() && !validate_pin(pin) {
        bail!("Invalid PIN");
    }
    let mut user = load_user(username).await?.context("user not found")?;
    if !pin.is_empty() {
        user.pin_hash = hash_pin(pin).await?;
    }
    user.biometrics_enabled = biometrics_enabled;
    store_user(&user).await?;
    let _ = crate::veilid::sample_collector::collect_structured(
        crate::veilid::pattern_extractor::extract_structured_pattern(&[
            "pin_hash",
            "biometrics_enabled",
        ]),
    );
    enqueue_user_sync(&user, OpType::Security).await;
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
    let _ = crate::veilid::sample_collector::collect_structured(
        crate::veilid::pattern_extractor::extract_structured_pattern(&[
            "username",
            "dob",
            "terms_accepted",
        ]),
    );
    enqueue_user_sync(&user, OpType::Profile).await;
    Ok(())
}
