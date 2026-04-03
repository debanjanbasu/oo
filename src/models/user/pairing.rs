use std::sync::Arc;

use super::{store, store_user, session_crypto::{get_session_crypto, set_session_crypto}, User};
use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex},
    helpers::{
        encryption::{derive_dht_secret_from_password, hash_password_with_pepper},
        login_signup::validate_password,
        spawn,
    },
    identity::record as identity_record,
    models::{app_state::AppState, totp::TotpTokenList},
    router::nav_item::NAV_ITEMS,
    veilid::dict_sync,
};
use anyhow::{Result, bail};
use dioxus::logger::tracing::debug;
use veilid_core::{KeyPair, bytes::Bytes};
use zeroize::Zeroize;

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
    let dht_secret = derive_dht_secret_from_password(password).await?;
    crypto!(crypto);

    // Pull identity from DHT
    let (profile, security, app_state, pointers) =
        identity_record::sync_from_dht(dht_key.clone(), &dht_secret).await?;

    // Re-encrypt the keypair with this device's password
    let nonce = crypto.random_nonce().await;
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let keypair_encrypted = crypto
        .encrypt_aead(
            Bytes::copy_from_slice(&plaintext_bytes),
            &nonce,
            &dht_secret,
            None,
        )
        .await?;
    plaintext_bytes.zeroize();

    let user = User {
        username: profile.username.into(),
        keypair_encrypted,
        nonce: nonce.bytes(),
        dht_key: Arc::from(dht_key.to_string()),
        dob: profile.dob,
        pin_hash: security.pin_hash,
        terms_accepted: profile.terms_accepted,
        biometrics_enabled: security.biometrics_enabled,
        keypair: Some(keypair.clone()),
        sync_pointers: Some(pointers),
    };
    store_user(&user).await?;
    if remember_me {
        store::store_password_hash(&user.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.username).await?;

    set_session_crypto(&user.username, keypair, dht_secret);

    // Background sync: pull child records, app state, and dictionaries.
    // Runs after session crypto is set so the user can use the app immediately.
    // Automerge CRDTs ensure concurrent local mutations merge safely.
    let username = user.username().to_string();
    spawn(async move {
        let Some(session) = get_session_crypto(&username) else {
            return;
        };

        // Persist synced nav order so AppState::hydrate picks it up
        if !app_state.nav_order.is_empty() {
            let nav_items = app_state.nav_order.iter()
                .filter_map(|label| NAV_ITEMS.iter().find(|n| n.label == label.as_str()).copied())
                .collect();
            let local_state = AppState { nav_bar_items: nav_items, last_active_route: String::new() };
            if let Err(e) = local_state.persist(&username).await {
                debug!("Failed to persist app state during pairing: {e}");
            }
        }

        identity_record::pull_and_merge_child::<TotpTokenList>(&username, &dht_key, &session.dht_secret, &session.keypair).await;
        identity_record::pull_and_merge_child::<ContactList>(&username, &dht_key, &session.dht_secret, &session.keypair).await;
        identity_record::pull_and_merge_child::<ConversationIndex>(&username, &dht_key, &session.dht_secret, &session.keypair).await;

        if let Err(e) = dict_sync::check_and_sync(dht_key, &session.dht_secret).await {
            debug!("Dictionary sync during pairing failed: {e}");
        }
    });

    Ok(user)
}

