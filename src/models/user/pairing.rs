use super::{store, store_user, session_crypto::set_session_crypto, User};
use crate::{
    helpers::{
        encryption::{app_pepper, hash_password_with_pepper},
        login_signup::validate_password,
        sync::store_trait::{DhtSyncable, Mergeable},
    },
    models::totp::TotpTokenList,
    veilid::dht_sync,
};
use anyhow::{Context, Result, bail};
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, bytes::Bytes};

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
    let password_hash = hash_password_with_pepper(password).await?;
    crypto!(crypto);
    let pepper = app_pepper()?;
    let dht_secret = crypto
        .derive_shared_secret(Bytes::copy_from_slice(password_hash.as_bytes()), pepper.into())
        .await?;

    // Pull identity from DHT
    let (profile, security, _app_state, _pointers) =
        dht_sync::sync_from_dht(dht_key.clone(), &dht_secret).await?;

    // Re-encrypt the keypair with this device's password
    let nonce = crypto.random_nonce().await;
    let keypair_encrypted = crypto
        .encrypt_aead(
            Bytes::from(keypair.to_string().into_bytes()),
            &nonce,
            &dht_secret,
            None,
        )
        .await?;

    let user = User {
        username: profile.username,
        keypair_encrypted,
        nonce: nonce.bytes(),
        dht_key: dht_key.to_string(),
        dob: profile.dob,
        pin_hash: String::from_utf8(security.pin_hash).context("invalid PIN hash in DHT")?,
        terms_accepted: profile.terms_accepted,
        biometrics_enabled: security.biometrics_enabled,
        keypair: Some(keypair.clone()),
    };
    store_user(&user).await?;
    if remember_me {
        store::store_password_hash(&user.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.username).await?;

    // Pull TOTP tokens from child record before session crypto consumes keypair/secret
    pull_totp_on_pair(&user.username, dht_key, &dht_secret, &keypair).await;

    set_session_crypto(&user.username, keypair, dht_secret);

    Ok(user)
}

/// Pulls TOTP tokens from the child DHT record during device pairing.
///
/// Best-effort: failures are logged but don't block the pairing flow.
async fn pull_totp_on_pair(
    username: &str,
    dht_key: veilid_core::RecordKey,
    secret: &veilid_core::SharedSecret,
    keypair: &KeyPair,
) {
    let result: Result<()> = async {
        let totp_key = dht_sync::resolve_child_key_for::<TotpTokenList>(dht_key, secret, keypair).await?;

        let remote_tokens = TotpTokenList::load_from_dht(totp_key, secret).await?;
        if !remote_tokens.tokens.is_empty() {
            let mut local_tokens = TotpTokenList::load_local(username.as_bytes()).await?;
            local_tokens.merge(&remote_tokens);
            local_tokens.save_local(username.as_bytes()).await?;
        }

        Ok(())
    }
    .await;

    if let Err(e) = result {
        debug!("Failed to pull TOTP tokens during pairing: {e}");
    }
}
