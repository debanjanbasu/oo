use super::{
    auth::{decrypt_keypair, encrypt_keypair},
    require_user,
    session_crypto::set_session_crypto,
    store, store_user,
    sync_bridge::dht_secret_for_username,
};
use crate::{
    config, helpers::async_utils::now_epoch_secs, models::pending_operation::OpType,
    storage::background_errors::report_nonfatal, user::validation::validate_password,
};
use anyhow::Result;
use dioxus::prelude::ReadableExt;
use zeroize::Zeroizing;

/// Typed error for password-change failures.
#[derive(Debug, thiserror::Error)]
pub enum PasswordChangeError {
    #[error("Incorrect password")]
    IncorrectPassword,
    #[error("Invalid new password")]
    InvalidNewPassword,
    #[error("Password update failed")]
    Internal(#[from] anyhow::Error),
}

/// Changes the user's password by re-encrypting the keypair.
///
/// After local update, enqueues:
/// 1. `Keypair` — sync re-encrypted blob to DHT subkey 3
/// 2. `ReencryptSubkeys` — re-encrypt subkeys 0–2, 4 from old→new secret
pub async fn change_password(
    username: &str,
    old_password: &str,
    new_password: &str,
) -> std::result::Result<(), PasswordChangeError> {
    if !validate_password(new_password) {
        return Err(PasswordChangeError::InvalidNewPassword);
    }

    // Lock to prevent concurrent mutations from overwriting the re-encrypted keypair
    let guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

    crypto!(crypto);
    let mut user = require_user(username).await?;

    // Capture the old DHT secret BEFORE updating session crypto
    let old_dht_secret = dht_secret_for_username(username).await;

    // Decrypt keypair with old password (respects per-user salt)
    let old_hash =
        Zeroizing::new(crate::helpers::encryption::hash_password_with_pepper(old_password).await?);
    let (keypair, old_secret_from_password) = decrypt_keypair(
        old_hash.as_bytes(),
        &user.encrypted_keypair.ciphertext,
        &user.encrypted_keypair.nonce,
    )
    .await
    .map_err(|_| PasswordChangeError::IncorrectPassword)?;

    // Re-encrypt with new password — DHT secret stays pepper-based for cross-device compat
    let new_secret =
        crate::helpers::encryption::derive_dht_secret_from_password(new_password).await?;
    user.encrypted_keypair = encrypt_keypair(&keypair, &new_secret).await?;
    store_user(&user).await?;

    drop(guard); // Release lock before network operations

    // Update stored hash if the user has "remember me" active (non-fatal — user
    // is already re-encrypted, failing to update the hash just means next auto-login
    // will prompt for the password again)
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
        && let Ok(new_hash) = crate::helpers::encryption::hash_password_with_pepper(new_password)
            .await
            .map(Zeroizing::new)
        && let Err(e) = store::store_password_hash(username, new_hash.as_bytes()).await
    {
        report_nonfatal(
            "user.password",
            "Failed to update remembered password hash after password change",
            e,
        );
    }
    // Enqueue DHT sync: keypair blob + deferred re-encryption of all subkeys
    if !user.dht_key().is_empty() {
        // Sync the re-encrypted keypair blob to DHT subkey 3
        user.enqueue_if_identity(OpType::Keypair, Vec::<u8>::new())
            .await?;
        let old_secret = old_dht_secret.unwrap_or_else(|| old_secret_from_password.clone());
        // Keep password change local-first: never perform direct network re-encryption here.
        // Queue encrypted old-secret material for the background sync pipeline.
        let nonce = crypto.random_nonce();
        let old_secret_bytes = old_secret.value().bytes();
        let encrypted_old_secret = crypto
            .encrypt_aead(&old_secret_bytes, &nonce, &new_secret, None)
            .map_err(anyhow::Error::from)?;
        let mut payload = Vec::with_capacity(nonce.bytes().len() + encrypted_old_secret.len());
        payload.extend_from_slice(&nonce.bytes());
        payload.extend(encrypted_old_secret);
        crate::user::ctx::UserCtx::from_user(&user)
            .enqueue(OpType::ReencryptSubkeys, payload)
            .await?;
    }
    set_session_crypto(username, keypair, new_secret);

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinStatus {
    Ready { attempts: u32 },
    Cooldown { attempts: u32, until: u64 },
    Exhausted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinVerifyResult {
    Verified,
    Incorrect { attempts: u32 },
    Cooldown { attempts: u32, until: u64 },
    Exhausted,
}

const fn pin_status_from_state(state: store::PinAttemptState, now: u64) -> PinStatus {
    if state.count >= config::pin_gate::MAX_PIN_ATTEMPTS {
        PinStatus::Exhausted
    } else if state.locked_until > now {
        PinStatus::Cooldown {
            attempts: state.count,
            until: state.locked_until,
        }
    } else {
        PinStatus::Ready {
            attempts: state.count,
        }
    }
}

pub async fn pin_status(username: &str) -> Result<PinStatus> {
    Ok(pin_status_from_state(
        store::load_pin_attempt_state(username).await?,
        now_epoch_secs(),
    ))
}

/// Hashes a PIN using Argon2 with a random salt.
///
/// Used during onboarding and PIN changes to store the PIN as an
/// Argon2 PHC string in the user profile.
pub(super) async fn hash_pin(pin: &str) -> Result<String> {
    crypto!(crypto);
    let nonce_bytes = crypto.random_nonce().bytes();
    let pin = Zeroizing::new(pin.as_bytes().to_vec());
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crate::helpers::encryption::crypto_system_sync()?;
        Ok(cs.hash_password(pin.as_slice(), &nonce_bytes)?)
    })
    .await?
}

/// Verifies a plaintext PIN against a stored Argon2 PHC hash.
async fn verify_pin_hash(pin: &str, pin_hash: &str) -> Result<bool> {
    if pin_hash.is_empty() {
        return Ok(false);
    }
    // Warm the crypto cache before entering spawn_blocking — ensures the VeilidAPI
    // handle is cached so the blocking thread can call crypto_system_sync().
    drop(crate::helpers::encryption::get_cached_crypto_system().await?);
    let pin = Zeroizing::new(pin.as_bytes().to_vec());
    let hash = pin_hash.to_string();
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crate::helpers::encryption::crypto_system_sync()?;
        Ok(cs.verify_password(pin.as_slice(), &hash)?)
    })
    .await?
}

/// Verifies a PIN against the locally stored user hash, with durable
/// brute-force tracking and persisted cooldown metadata.
pub async fn verify_pin(username: &str, pin: &str) -> Result<PinVerifyResult> {
    // Lock the entire read→verify→increment cycle to prevent concurrent
    // attempts from producing non-monotonic or duplicate counts.
    let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

    let now = now_epoch_secs();
    let mut state = store::load_pin_attempt_state(username).await?;
    match pin_status_from_state(state, now) {
        PinStatus::Ready { .. } => {
            state.locked_until = 0;
        }
        PinStatus::Cooldown { attempts, until } => {
            return Ok(PinVerifyResult::Cooldown { attempts, until });
        }
        PinStatus::Exhausted => {
            return Ok(PinVerifyResult::Exhausted);
        }
    }

    let pin_hash = {
        // Fast path: check in-memory signal
        let guard = crate::USER.read();
        if let Some(user) = guard.as_ref()
            && user.username() == username
        {
            user.pin_hash().to_string()
        } else {
            drop(guard);
            require_user(username).await?.pin_hash().to_string()
        }
    };

    if verify_pin_hash(pin, &pin_hash).await? {
        store::clear_pin_attempt_state(username).await?;
        return Ok(PinVerifyResult::Verified);
    }

    state.count = state.count.saturating_add(1);
    if state.count >= config::pin_gate::MAX_PIN_ATTEMPTS {
        state.locked_until = 0;
        store::store_pin_attempt_state(username, state).await?;
        return Ok(PinVerifyResult::Exhausted);
    }
    if state.count >= config::pin_gate::LOCKOUT_THRESHOLD
        && state.count % config::pin_gate::LOCKOUT_THRESHOLD == 0
    {
        state.locked_until = now + config::pin_gate::COOLDOWN_SECS;
        store::store_pin_attempt_state(username, state).await?;
        return Ok(PinVerifyResult::Cooldown {
            attempts: state.count,
            until: state.locked_until,
        });
    }

    state.locked_until = 0;
    store::store_pin_attempt_state(username, state).await?;
    Ok(PinVerifyResult::Incorrect {
        attempts: state.count,
    })
}
