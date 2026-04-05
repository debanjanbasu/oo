use super::{
    load_user, require_user, store, store_user,
    auth::decrypt_keypair,
    session_crypto::set_session_crypto,
    sync::dht_secret_for_username,
};
use crate::{
    helpers::{
        encryption::{derive_dht_secret_from_password, hash_password_with_pepper},
        login_signup::validate_password,
        sync::background_errors::report_nonfatal,
        user_ctx::UserCtx,
    },
    models::pending_operation::OpType,
    sync::queue as sync_queue,
    identity::record as identity_record,
    veilid::core::parse_record_key,
};
use anyhow::{Result, bail};
use dioxus::prelude::ReadableExt;
use thiserror::Error;

/// Typed error for password-change failures.
#[derive(Debug, Error)]
pub enum PasswordChangeError {
    #[error("Incorrect password")]
    IncorrectPassword,
}

use zeroize::{Zeroize, Zeroizing};

/// Changes the user's password by re-encrypting the keypair.
///
/// After local update, enqueues:
/// 1. `Keypair` — sync re-encrypted blob to DHT subkey 3
/// 2. `ReencryptSubkeys` — re-encrypt subkeys 0–2, 4 from old→new secret
pub async fn change_password(username: &str, old_password: &str, new_password: &str) -> Result<()> {
    if !validate_password(new_password) {
        bail!("Invalid new password");
    }
    crypto!(crypto);
    let mut user = require_user(username).await?;

    // Capture the old DHT secret BEFORE updating session crypto
    let old_dht_secret = dht_secret_for_username(username).await;

    // Decrypt keypair with old password
    let old_hash = Zeroizing::new(hash_password_with_pepper(old_password).await?);
    let (keypair, old_secret_from_password) = decrypt_keypair(
        old_hash.as_bytes(), &user.encrypted_keypair.ciphertext, &user.encrypted_keypair.nonce,
    ).await.map_err(|_| PasswordChangeError::IncorrectPassword)?;
    let mut plaintext_bytes = keypair.to_string().into_bytes();

    // Re-encrypt with new password
    let new_secret = derive_dht_secret_from_password(new_password).await?;
    let new_nonce = crypto.random_nonce();
    let keypair_encrypted = crypto
        .encrypt_aead(&plaintext_bytes, &new_nonce, &new_secret, None)?;
    plaintext_bytes.zeroize();

    user.encrypted_keypair.ciphertext = keypair_encrypted.into();
    user.encrypted_keypair.nonce = new_nonce.bytes();
    store_user(&user).await?;

    // Update stored hash if the user has "remember me" active (non-fatal — user
    // is already re-encrypted, failing to update the hash just means next auto-login
    // will prompt for the password again)
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
        && let Ok(new_hash) = hash_password_with_pepper(new_password).await.map(Zeroizing::new)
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
        UserCtx::from_user(&user).enqueue_if_identity(OpType::Keypair, Vec::<u8>::new()).await?;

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
                UserCtx::from_user(&user).enqueue(OpType::ReencryptSubkeys, payload).await?;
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

/// Verifies a PIN against the locally stored user hash.
pub async fn verify_pin(username: &str, pin: &str) -> Result<bool> {
    // Fast path: check in-memory signal to avoid TableDB round-trip
    {
        let guard = crate::USER.read();
        if let Some(user) = guard.as_ref()
            && user.username() == username
        {
            return verify_pin_hash(pin, user.pin_hash()).await;
        }
    }
    let Some(user) = load_user(username).await? else {
        return Ok(false);
    };
    verify_pin_hash(pin, user.pin_hash()).await
}
