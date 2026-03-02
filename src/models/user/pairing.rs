use super::{store, store_user, session_crypto::set_session_crypto, User};
use crate::{
    helpers::{
        encryption::app_pepper,
        login_signup::validate_password,
    },
    veilid::dht_sync,
};
use anyhow::{Context, Result, bail};
use veilid_core::KeyPair;

/// Creates a local user from a pairing payload (DHT key + keypair + password).
///
/// Pulls identity from DHT, re-encrypts the keypair with the provided
/// password, and stores the user locally.
pub async fn new_device_login(
    dht_key: veilid_core::RecordKey,
    keypair: KeyPair,
    password: &str,
    remember_me: bool,
) -> Result<User> {
    if !validate_password(password) {
        bail!("Invalid password");
    }
    crypto!(crypto);
    let pepper = app_pepper()?;
    let password_hash = crypto.hash_password(password.as_bytes(), pepper).await?;
    let dht_secret = crypto
        .derive_shared_secret(password_hash.as_bytes(), pepper)
        .await?;

    // Pull identity from DHT
    let (profile, security, _app_state) =
        dht_sync::sync_from_dht(dht_key.clone(), &dht_secret).await?;

    // Re-encrypt the keypair with this device's password
    let mut keypair_bytes = keypair.to_string().into_bytes();
    let nonce = crypto.random_nonce().await;
    crypto
        .encrypt_in_place_aead(&mut keypair_bytes, &nonce, &dht_secret, None)
        .await?;

    let user = User {
        username: profile.username,
        keypair_encrypted: keypair_bytes,
        nonce: nonce.bytes().to_vec(),
        dht_key: dht_key.to_string(),
        dob: profile.dob,
        pin_hash: String::from_utf8(security.pin_hash).context("invalid PIN hash in DHT")?,
        terms_accepted: profile.terms_accepted,
        biometrics_enabled: security.biometrics_enabled,
        keypair: Some(keypair.clone()),
    };
    store_user(&user).await?;
    set_session_crypto(&user.username, keypair, dht_secret);
    if remember_me {
        store::store_password_hash(&user.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.username).await?;
    Ok(user)
}
