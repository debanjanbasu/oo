use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
    sync::dht_secret_for_username,
};
use crate::{
    helpers::{
        encryption::{app_pepper, hash_password_with_pepper},
        login_signup::validate_password,
    },
    models::pending_operation::{OpType, PendingOperation},
    veilid::{pending_ops, sync_queue},
};
use anyhow::{Context, Result, bail};
use std::{str, str::FromStr};
use veilid_core::{KeyPair, Nonce, bytes::Bytes};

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
    let pepper = app_pepper()?;
    let mut user = load_user(username).await?.context("user not found")?;

    // Capture the old DHT secret BEFORE updating session crypto
    let old_dht_secret = dht_secret_for_username(username).await;

    // Decrypt keypair with old password
    let encrypted = user.keypair_encrypted.clone();
    let nonce_bytes = user.nonce.clone();
    let old_hash = hash_password_with_pepper(old_password).await?;
    let old_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(old_hash.as_bytes()), pepper.into())
        .await?;
    let old_nonce = Nonce::new(nonce_bytes.as_ref());
    let decrypted = crypto
        .decrypt_aead(encrypted, &old_nonce, &old_secret, None)
        .await
        .map_err(|_| anyhow::anyhow!("Incorrect password"))?;
    let keypair = KeyPair::from_str(str::from_utf8(&decrypted).context("Invalid keypair data")?)
        .context("Invalid keypair")?;

    // Re-encrypt with new password
    let new_hash = hash_password_with_pepper(new_password).await?;
    let new_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(new_hash.as_bytes()), pepper.into())
        .await?;
    let new_nonce = crypto.random_nonce().await;
    let keypair_encrypted = crypto
        .encrypt_aead(decrypted, &new_nonce, &new_secret, None)
        .await?;

    user.keypair_encrypted = keypair_encrypted;
    user.nonce = new_nonce.bytes();
    store_user(&user).await?;

    // Update stored hash if the user has "remember me" active
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
    {
        store::store_password_hash(username, new_hash.as_bytes()).await?;
    }
    set_session_crypto(username, keypair, new_secret);

    // Enqueue DHT sync: keypair blob + re-encryption of all subkeys
    if !user.dht_key().is_empty() {
        let seq = pending_ops::next_sequence_number().await?;

        // Sync the re-encrypted keypair blob to DHT subkey 3
        pending_ops::enqueue(PendingOperation::new(
            username, OpType::Keypair, Vec::new(), seq,
        )).await?;

        // Re-encrypt AEAD subkeys 0-2, 4 with new secret
        // Payload carries the old secret so the sync handler can decrypt existing data
        if let Some(old_secret) = old_dht_secret {
            pending_ops::enqueue(PendingOperation::new(
                username, OpType::ReencryptSubkeys, old_secret.value().bytes().to_vec(), seq + 1,
            )).await?;
        }

        sync_queue::notify_sync();
    }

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
