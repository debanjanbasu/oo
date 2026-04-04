use std::sync::Arc;

use super::{store, store_user, session_crypto::{get_session_crypto, set_session_crypto}, EncryptedKeypair, User, UserIdentity, UserProfile, UserRuntime, UserSecurity};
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
use dioxus::logger::tracing::warn;
use veilid_core::KeyPair;
use zeroize::{Zeroize, Zeroizing};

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
    let password_hash = Zeroizing::new(hash_password_with_pepper(password).await?);
    let dht_secret = derive_dht_secret_from_password(password).await?;
    crypto!(crypto);

    // Pull identity from DHT
    let (profile, security, app_state, pointers) =
        identity_record::sync_from_dht(dht_key.clone(), &dht_secret).await?;

    // Re-encrypt the keypair with this device's password
    let nonce = crypto.random_nonce();
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let keypair_encrypted = crypto
        .encrypt_aead(&plaintext_bytes, &nonce, &dht_secret, None)?;
    plaintext_bytes.zeroize();

    let user = User {
        identity: UserIdentity {
            username: profile.username.into(),
            dht_key: Arc::from(dht_key.to_string()),
        },
        encrypted_keypair: EncryptedKeypair {
            ciphertext: keypair_encrypted.into(),
            nonce: nonce.bytes(),
        },
        profile: UserProfile {
            dob: profile.dob,
            terms_accepted: profile.terms_accepted,
        },
        security: UserSecurity {
            pin_hash: security.pin_hash,
            biometrics_enabled: security.biometrics_enabled,
        },
        runtime: UserRuntime {
            keypair: Some(keypair.clone()),
            sync_pointers: Some(pointers),
        },
    };
    store_user(&user).await?;
    if remember_me {
        store::store_password_hash(&user.identity.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.identity.username).await?;

    set_session_crypto(&user.identity.username, keypair, dht_secret);

    // Background sync: pull child records, app state, and dictionaries.
    // Runs after session crypto is set so the user can use the app immediately.
    // Automerge CRDTs ensure concurrent local mutations merge safely.
    let username = user.username().to_string();
    spawn(async move {
        let Some(session) = get_session_crypto(&username) else {
            return;
        };

        if !app_state.nav_order.is_empty() {
            let nav_items = app_state.nav_order.iter()
                .filter_map(|label| NAV_ITEMS.iter().find(|n| n.label == label.as_str()).copied())
                .collect();
            let local_state = AppState { nav_bar_items: nav_items, last_active_route: String::new(), theme: app_state.theme.clone() };
            if let Err(e) = local_state.persist(&username).await {
                warn!("Failed to persist app state after pairing: {e}");
            }
        }

        if let Err(e) = identity_record::pull_and_merge_child::<TotpTokenList>(&username, &dht_key, &session.dht_secret, &session.keypair).await {
            warn!("Failed to pull TOTP list after pairing: {e}");
        }
        if let Err(e) = identity_record::pull_and_merge_child::<ContactList>(&username, &dht_key, &session.dht_secret, &session.keypair).await {
            warn!("Failed to pull contact list after pairing: {e}");
        }
        if let Err(e) = identity_record::pull_and_merge_child::<ConversationIndex>(&username, &dht_key, &session.dht_secret, &session.keypair).await {
            warn!("Failed to pull conversation index after pairing: {e}");
        }

        if let Err(e) = dict_sync::check_and_sync(dht_key, &session.dht_secret).await {
            warn!("Dict sync check failed after pairing: {e}");
        }
    });

    Ok(user)
}

