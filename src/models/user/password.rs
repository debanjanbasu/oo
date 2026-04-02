use std::str::FromStr;

use super::{
    load_user, store, store_user,
    auth::decrypt_keypair,
    session_crypto::set_session_crypto,
    sync::dht_secret_for_username,
};
use crate::{
    helpers::{
        encryption::{derive_dht_secret_from_password, hash_password_with_pepper},
        login_signup::validate_password,
    },
    models::pending_operation::{OpType, PendingOperation},
    veilid::{dht_sync, pending_ops, sync_queue},
};
use anyhow::{Context, Result, bail};
use thiserror::Error;

/// Typed error for password-change failures.
#[derive(Debug, Error)]
pub enum PasswordChangeError {
    #[error("Incorrect password")]
    IncorrectPassword,
}

use dioxus::logger::tracing::warn;
use veilid_core::{RecordKey, bytes::Bytes};
use zeroize::Zeroize;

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
    let mut user = load_user(username).await?.context("user not found")?;

    // Capture the old DHT secret BEFORE updating session crypto
    let old_dht_secret = dht_secret_for_username(username).await;

    // Decrypt keypair with old password
    let mut old_hash = hash_password_with_pepper(old_password).await?;
    let (keypair, _old_secret) = decrypt_keypair(
        old_hash.as_bytes(), &user.keypair_encrypted, &user.nonce,
    ).await.map_err(|_| PasswordChangeError::IncorrectPassword)?;
    old_hash.zeroize();
    let mut plaintext_bytes = keypair.to_string().into_bytes();

    // Re-encrypt with new password
    let new_secret = derive_dht_secret_from_password(new_password).await?;
    let new_nonce = crypto.random_nonce().await;
    let keypair_encrypted = crypto
        .encrypt_aead(Bytes::copy_from_slice(&plaintext_bytes), &new_nonce, &new_secret, None)
        .await?;
    plaintext_bytes.zeroize();

    user.keypair_encrypted = keypair_encrypted;
    user.nonce = new_nonce.bytes();
    store_user(&user).await?;

    // Update stored hash if the user has "remember me" active (non-fatal — user
    // is already re-encrypted, failing to update the hash just means next auto-login
    // will prompt for the password again)
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
    {
        match hash_password_with_pepper(new_password).await {
            Ok(new_hash) => {
                if let Err(e) = store::store_password_hash(username, new_hash.as_bytes()).await {
                    warn!("Failed to update stored password hash: {e}");
                }
            }
            Err(e) => warn!("Failed to hash new password for remember-me: {e}"),
        }
    }
    // Enqueue DHT sync: keypair blob + re-encryption of all subkeys
    if !user.dht_key().is_empty() {
        let seq1 = pending_ops::next_sequence_number().await?;

        // Sync the re-encrypted keypair blob to DHT subkey 3
        pending_ops::enqueue(PendingOperation::new(
            username, OpType::Keypair, Vec::new(), seq1,
        )).await?;

        // Re-encrypt AEAD subkeys 0-2, 4 with new secret
        if let Some(old_secret) = old_dht_secret
            && let Ok(dht_key) = RecordKey::from_str(user.dht_key())
        {
            // Try immediate re-encryption; fall back to queue on failure
            if let Err(e) = dht_sync::reencrypt_subkeys(&dht_key, &old_secret, &new_secret, &user).await {
                warn!("Immediate re-encryption failed, queueing: {e}");
                // Encrypt the old secret with the new secret before persisting
                // to avoid storing key material in plaintext in the queue.
                let nonce = crypto.random_nonce().await;
                let encrypted_old_secret = crypto
                    .encrypt_aead(
                        Bytes::from(old_secret.value().bytes().to_vec()),
                        &nonce,
                        &new_secret,
                        None,
                    )
                    .await?;
                let mut payload = Vec::with_capacity(nonce.bytes().len() + encrypted_old_secret.len());
                payload.extend_from_slice(&nonce.bytes());
                payload.extend(encrypted_old_secret);
                let seq2 = pending_ops::next_sequence_number().await?;
                pending_ops::enqueue(PendingOperation::new(
                    username, OpType::ReencryptSubkeys, payload, seq2,
                )).await?;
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
    Ok(crypto.hash_password(
        Bytes::copy_from_slice(pin.as_bytes()),
        crypto.random_nonce().await.bytes(),
    ).await?)
}

/// Verifies a plaintext PIN against a stored Argon2 PHC hash.
pub async fn verify_pin_hash(pin: &str, pin_hash: &str) -> Result<bool> {
    if pin_hash.is_empty() {
        return Ok(false);
    }
    crypto!(crypto);
    Ok(crypto.verify_password(Bytes::copy_from_slice(pin.as_bytes()), pin_hash).await?)
}

/// Verifies a PIN against the locally stored user hash.
pub async fn verify_pin(username: &str, pin: &str) -> Result<bool> {
    let Some(user) = load_user(username).await? else {
        return Ok(false);
    };
    verify_pin_hash(pin, user.pin_hash()).await
}
