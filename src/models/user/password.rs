use super::{
    load_user, store, store_user,
    session_crypto::set_session_crypto,
};
use crate::helpers::{
    encryption::app_pepper,
    login_signup::validate_password,
};
use anyhow::{Context, Result, bail};
use std::{mem, str, str::FromStr};
use veilid_core::{KeyPair, Nonce, bytes::Bytes};

/// Changes the user's password by re-encrypting the keypair.
pub async fn change_password(username: &str, old_password: &str, new_password: &str) -> Result<()> {
    if !validate_password(new_password) {
        bail!("Invalid new password");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let mut user = load_user(username).await?.context("user not found")?;

    // Decrypt keypair with old password
    let encrypted = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    let old_hash = crypto
        .hash_password(Bytes::copy_from_slice(old_password.as_bytes()), pepper.into())
        .await?;
    let old_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(old_hash.as_bytes()), pepper.into())
        .await?;
    let old_nonce = Nonce::new(nonce_bytes.as_slice());
    let decrypted = crypto
        .decrypt_aead(Bytes::from(encrypted), &old_nonce, &old_secret, None)
        .await
        .map_err(|_| anyhow::anyhow!("Incorrect password"))?;
    let keypair = KeyPair::from_str(str::from_utf8(&decrypted).context("Invalid keypair data")?)
        .context("Invalid keypair")?;

    // Re-encrypt with new password
    let new_hash = crypto
        .hash_password(Bytes::copy_from_slice(new_password.as_bytes()), pepper.into())
        .await?;
    let new_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(new_hash.as_bytes()), pepper.into())
        .await?;
    let new_nonce = crypto.random_nonce().await;
    let keypair_encrypted = crypto
        .encrypt_aead(decrypted, &new_nonce, &new_secret, None)
        .await?
        .to_vec();

    user.keypair_encrypted = keypair_encrypted;
    user.nonce = new_nonce.bytes().to_vec();
    store_user(&user).await?;

    // Update stored hash if the user has "remember me" active
    if let Some(hash) = store::load_password_hash_opt(username).await?
        && !hash.is_empty()
    {
        store::store_password_hash(username, new_hash.as_bytes()).await?;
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
