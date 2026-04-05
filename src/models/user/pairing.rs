use std::sync::Arc;

use super::{store, store_user, session_crypto::{get_session_crypto, set_session_crypto}, EncryptedKeypair, User, UserIdentity, UserProfile, UserRuntime, UserSecurity};
use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    helpers::{
        encryption::{derive_dht_secret_from_password, hash_password_with_pepper},
        login_signup::validate_password,
        sync::background_errors::{report_nonfatal, spawn_report},
        sync::store_trait::pull_and_merge,
    },
    identity::models::{SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
    identity::record as identity_record,
    models::{app_state::AppState, totp::TotpTokenList},
    veilid::dict_sync,
};
use anyhow::{Result, bail};
use veilid_core::{KeyPair, RecordKey, SharedSecret};
use zeroize::{Zeroize, Zeroizing};

type HydratedIdentity = (
    SyncProfile,
    SyncSecurity,
    SyncAppState,
    SyncPointers,
);

async fn hydrate_identity_profile(dht_key: &RecordKey, dht_secret: &SharedSecret) -> Result<HydratedIdentity> {
    identity_record::sync_from_dht(dht_key.clone(), dht_secret).await
}

async fn build_local_user(
    dht_key: &RecordKey,
    keypair: &KeyPair,
    dht_secret: &SharedSecret,
    profile: SyncProfile,
    security: SyncSecurity,
    pointers: SyncPointers,
) -> Result<User> {
    crypto!(crypto);
    let nonce = crypto.random_nonce();
    let mut plaintext_bytes = keypair.to_string().into_bytes();
    let keypair_encrypted = crypto
        .encrypt_aead(&plaintext_bytes, &nonce, dht_secret, None)?;
    plaintext_bytes.zeroize();

    Ok(User {
        identity: UserIdentity {
            username: profile.username.into(),
            dht_key: Arc::from(dht_key.to_string()),
            account_id: super::generate_account_id(&*crypto).into(),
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
    })
}

fn post_pairing_hydration(
    username: String,
    account_id: String,
    dht_key: RecordKey,
    app_state: SyncAppState,
) {
    spawn_report("user.pairing", "Background pairing hydration failed", async move {
        let Some(session) = get_session_crypto(&username) else {
            return Ok(());
        };

        if !app_state.nav_order.is_empty() {
            let local_state = AppState {
                nav_order: app_state.nav_order.clone(),
                last_active_route: String::new(),
                theme: app_state.theme.clone(),
            };
            if let Err(e) = crate::helpers::sync::store_trait::save_local::<AppState>(
                account_id.as_bytes(), &local_state,
            ).await {
                report_nonfatal("user.pairing", "Failed to persist app state after pairing", e);
            }
        }

        let (totp_res, contacts_res, conv_res) = tokio::join!(
            pull_and_merge::<TotpTokenList>(&account_id, &dht_key, &session.dht_secret, &session.keypair),
            pull_and_merge::<ContactList>(&account_id, &dht_key, &session.dht_secret, &session.keypair),
            pull_and_merge::<ConversationIndex>(&account_id, &dht_key, &session.dht_secret, &session.keypair),
        );
        if let Err(e) = totp_res {
            report_nonfatal("user.pairing", "Failed to pull TOTP list after pairing", e);
        }
        if let Err(e) = contacts_res {
            report_nonfatal("user.pairing", "Failed to pull contact list after pairing", e);
        }
        if let Err(e) = conv_res {
            report_nonfatal("user.pairing", "Failed to pull conversation index after pairing", e);
        }

        // Eagerly hydrate ALL conversations — pull key rings, manifests,
        // rosters, and message history from DHT before the old device goes offline.
        chat_record::hydrate_all_conversations(
            &account_id,
            &dht_key.to_string(),
            &session.keypair,
        )
        .await;

        if let Err(e) = dict_sync::check_and_sync(dht_key, &session.dht_secret).await {
            report_nonfatal("user.pairing", "Dict sync check failed after pairing", e);
        }
        Ok(())
    });
}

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
    let (profile, security, app_state, pointers) = hydrate_identity_profile(&dht_key, &dht_secret).await?;
    let user = build_local_user(&dht_key, &keypair, &dht_secret, profile, security, pointers).await?;

    store_user(&user).await?;
    if remember_me {
        store::store_password_hash(&user.identity.username, password_hash.as_bytes()).await?;
    }
    store::store_last_active(&user.identity.username).await?;

    set_session_crypto(&user.identity.username, keypair, dht_secret);

    // Background sync: pull child records, app state, and dictionaries.
    // Runs after session crypto is set so the user can use the app immediately.
    // Automerge CRDTs ensure concurrent local mutations merge safely.
    post_pairing_hydration(
        user.username().to_string(),
        user.account_id().to_string(),
        dht_key,
        app_state,
    );

    Ok(user)
}
