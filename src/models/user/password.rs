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
use veilid_core::{KeyPair, Nonce};

/// Changes the user's password by re-encrypting the keypair.
pub async fn change_password(username: &str, old_password: &str, new_password: &str) -> Result<()> {
    if !validate_password(new_password) {
        bail!("Invalid new password");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let mut user = load_user(username).await?.context("user not found")?;

    // Decrypt keypair with old password
    let mut data = mem::take(&mut user.keypair_encrypted);
    let nonce_bytes = mem::take(&mut user.nonce);
    let old_hash = crypto.hash_password(old_password.as_bytes(), pepper).await?;
    let old_secret = crypto
        .derive_shared_secret(old_hash.as_bytes(), pepper)
        .await?;
    let old_nonce = Nonce::new(nonce_bytes.as_slice());
    crypto
        .decrypt_in_place_aead(&mut data, &old_nonce, &old_secret, None)
        .await
        .map_err(|_| anyhow::anyhow!("Incorrect password"))?;
    let keypair = KeyPair::from_str(str::from_utf8(&data).context("Invalid keypair data")?)
        .context("Invalid keypair")?;

    // Re-encrypt with new password
    let new_hash = crypto.hash_password(new_password.as_bytes(), pepper).await?;
    let new_secret = crypto
        .derive_shared_secret(new_hash.as_bytes(), pepper)
        .await?;
    let new_nonce = crypto.random_nonce().await;
    crypto
        .encrypt_in_place_aead(&mut data, &new_nonce, &new_secret, None)
        .await?;

    user.keypair_encrypted = data;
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

pub(super) async fn hash_pin(pin: &str) -> Result<String> {
    crypto!(crypto);
    let salt = crypto.random_nonce().await;
    Ok(crypto.hash_password(pin.as_bytes(), salt.bytes()).await?)
}

/// Verifies a plaintext PIN against a stored Argon2 PHC hash.
pub async fn verify_pin_hash(pin: &str, pin_hash: &str) -> Result<bool> {
    if pin_hash.is_empty() {
        return Ok(false);
    }
    crypto!(crypto);
    Ok(crypto.verify_password(pin.as_bytes(), pin_hash).await?)
}

/// Verifies a PIN against the locally stored user hash.
pub async fn verify_pin(username: &str, pin: &str) -> Result<bool> {
    let Some(user) = load_user(username).await? else {
        return Ok(false);
    };
    verify_pin_hash(pin, user.pin_hash()).await
}
