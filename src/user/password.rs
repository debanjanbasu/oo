use super::{
    load_user, require_user, store, store_user,
    auth::{decrypt_keypair, encrypt_keypair},
    session_crypto::set_session_crypto,
    sync_bridge::dht_secret_for_username,
};
use crate::{
    helpers::sync::background_errors::report_nonfatal,
    user::validation::validate_password,
    models::pending_operation::OpType,
    sync::queue as sync_queue,
    user::record as identity_record,
    veilid::core::parse_record_key,
};
use anyhow::{Result, bail};
use dioxus::prelude::ReadableExt;
use zeroize::Zeroizing;

/// Typed error for password-change failures.
#[derive(Debug, thiserror::Error)]
pub enum PasswordChangeError {
    #[error("Incorrect password")]
    IncorrectPassword,
}

/// Changes the user's password by re-encrypting the keypair.
///
/// After local update, enqueues:
/// 1. `Keypair` — sync re-encrypted blob to DHT subkey 3
/// 2. `ReencryptSubkeys` — re-encrypt subkeys 0–2, 4 from old→new secret
pub async fn change_password(username: &str, old_password: &str, new_password: &str) -> Result<()> {
    if !validate_password(new_password) {
        bail!("Invalid new password");
    }

    // Lock to prevent concurrent mutations from overwriting the re-encrypted keypair
    let guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;

    crypto!(crypto);
    let mut user = require_user(username).await?;

    // Capture the old DHT secret BEFORE updating session crypto
    let old_dht_secret = dht_secret_for_username(username).await;

    // Decrypt keypair with old password (respects per-user salt)
    let old_hash = Zeroizing::new(super::auth::hash_for_user(old_password, &user).await?);
    let (keypair, old_secret_from_password) = decrypt_keypair(
        old_hash.as_bytes(), &user.encrypted_keypair.ciphertext, &user.encrypted_keypair.nonce,
    ).await.map_err(|_| PasswordChangeError::IncorrectPassword)?;

    // Re-encrypt with new password — DHT secret stays pepper-based for cross-device compat
    let new_secret = crate::helpers::encryption::derive_dht_secret_from_password(new_password).await?;
    user.encrypted_keypair = encrypt_keypair(&keypair, &new_secret).await?;
    store_user(&user).await?;

    drop(guard); // Release lock before network operations

    // Update stored hash if the user has "remember me" active (non-fatal — user
    // is already re-encrypted, failing to update the hash just means next auto-login
    // will prompt for the password again)
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
        && let Ok(new_hash) = super::auth::hash_for_user(new_password, &user).await.map(Zeroizing::new)
        && let Err(e) = store::store_password_hash(username, new_hash.as_bytes()).await
    {
        report_nonfatal(
            "user.password",
            "Failed to update remembered password hash after password change",
            e,
        );
    }
    // Enqueue DHT sync: keypair blob + re-encryption of all subkeys
    if !user.dht_key().is_empty() {
        // Sync the re-encrypted keypair blob to DHT subkey 3
        user.enqueue_if_identity(OpType::Keypair, Vec::<u8>::new()).await?;

        // Re-encrypt AEAD subkeys 0-2, 4 with new secret
        if let Ok(dht_key) = parse_record_key(user.dht_key())
        {
            let old_secret = old_dht_secret.unwrap_or_else(|| old_secret_from_password.clone());
            // Try immediate re-encryption; fall back to queue on failure
            if let Err(e) = identity_record::reencrypt_subkeys(&dht_key, &old_secret, &new_secret, &user).await {
                report_nonfatal(
                    "user.password",
                    "Immediate re-encryption failed; queueing deferred re-encryption",
                    e,
                );
                // Encrypt the old secret with the new secret before persisting
                // to avoid storing key material in plaintext in the queue.
                let nonce = crypto.random_nonce();
                let old_secret_bytes = old_secret.value().bytes();
                let encrypted_old_secret = crypto
                    .encrypt_aead(&old_secret_bytes, &nonce, &new_secret, None)?;
                let mut payload = Vec::with_capacity(nonce.bytes().len() + encrypted_old_secret.len());
                payload.extend_from_slice(&nonce.bytes());
                payload.extend(encrypted_old_secret);
                crate::user::ctx::UserCtx::from_user(&user).enqueue(OpType::ReencryptSubkeys, payload).await?;
            }
        }

        sync_queue::notify_sync();
    }
    set_session_crypto(username, keypair, new_secret);

    Ok(())
}

/// Hashes a PIN using Argon2 with a random salt.
///
/// Used during onboarding and PIN changes to store the PIN as an
/// Argon2 PHC string in the user profile.
pub(super) async fn hash_pin(pin: &str) -> Result<String> {
    crypto!(crypto);
    let nonce_bytes = crypto.random_nonce().bytes();
    let pin = pin.as_bytes().to_vec();
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crate::helpers::encryption::crypto_system_sync()?;
        Ok(cs.hash_password(&pin, &nonce_bytes)?)
    })
    .await?
}

/// Verifies a plaintext PIN against a stored Argon2 PHC hash.
pub async fn verify_pin_hash(pin: &str, pin_hash: &str) -> Result<bool> {
    if pin_hash.is_empty() {
        return Ok(false);
    }
    drop(crate::helpers::encryption::get_cached_crypto_system().await?);
    let pin = pin.as_bytes().to_vec();
    let hash = pin_hash.to_string();
    crate::helpers::async_utils::spawn_blocking(move || {
        let cs = crate::helpers::encryption::crypto_system_sync()?;
        Ok(cs.verify_password(&pin, &hash)?)
    })
    .await?
}

/// Maximum PIN failures before lockout.
const MAX_PIN_ATTEMPTS: u32 = 10;

/// Verifies a PIN against the locally stored user hash, with brute-force tracking.
/// Returns `Ok(true)` on success (clears counter), `Ok(false)` on wrong PIN
/// (increments counter), or `Err` if locked out or on internal failure.
pub async fn verify_pin(username: &str, pin: &str) -> Result<bool> {
    let count = store::load_pin_attempts(username).await.unwrap_or(0);
    if count >= MAX_PIN_ATTEMPTS {
        bail!("PIN locked: too many failed attempts");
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
            let Some(user) = load_user(username).await? else {
                return Ok(false);
            };
            user.pin_hash().to_string()
        }
    };

    let ok = verify_pin_hash(pin, &pin_hash).await?;
    if ok {
        if let Err(e) = store::clear_pin_attempts(username).await {
            dioxus::logger::tracing::warn!("Failed to clear PIN attempts: {e}");
        }
    } else {
        let new_count = count + 1;
        if let Err(e) = store::store_pin_attempts(username, new_count).await {
            dioxus::logger::tracing::warn!("Failed to store PIN attempts: {e}");
        }
    }
    Ok(ok)
}
