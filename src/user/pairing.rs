use super::{
    User, load_user,
    auth::encrypt_keypair,
    generate_account_id,
    session_crypto::{get_session_crypto, set_session_crypto},
    store, store_user,
};
use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    helpers::encryption::derive_dht_secret_from_password,
    storage::{
        background_errors::{report_nonfatal, spawn_report},
        hydration_status::{
            clear_hydration_status, increment_hydration_completed, increment_hydration_failed,
            set_hydration_started, set_hydration_timed_out,
        },
        store_trait::pull_and_merge,
    },
    user::sync_models::{SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
    models::{app_state::AppState, totp::TotpTokenList},
    user::record as identity_record,
    user::validation::validate_password,
    veilid::dict_sync,
};
use anyhow::{Result, bail};
use veilid_core::{KeyPair, RecordKey, SharedSecret};
use zeroize::Zeroizing;

type HydratedIdentity = (SyncProfile, SyncSecurity, SyncAppState, SyncPointers);

async fn hydrate_identity_profile(
    dht_key: &RecordKey,
    dht_secret: &SharedSecret,
) -> Result<HydratedIdentity> {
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
    let encrypted_keypair = encrypt_keypair(keypair, dht_secret).await?;
    let mut user = User::new(
        profile.username,
        dht_key.to_string(),
        generate_account_id(&*crypto),
        encrypted_keypair,
        keypair.clone(),
        Vec::new(),
    );
    user.profile.dob = profile.dob;
    user.profile.terms_accepted = profile.terms_accepted;
    user.security.pin_hash = security.pin_hash;
    user.security.biometrics_enabled = security.biometrics_enabled;
    user.runtime.sync_pointers = Some(pointers);
    Ok(user)
}

#[allow(clippy::too_many_lines)]
fn post_pairing_hydration(
    username: String,
    account_id: String,
    dht_key: RecordKey,
    app_state: SyncAppState,
) {
    spawn_report(
        "user.pairing",
        "Background pairing hydration failed",
        async move {
            let Some(session) = get_session_crypto(&username) else {
                return Ok(());
            };

            if !app_state.nav_order.is_empty() {
                let local_state = AppState {
                    nav_order: app_state.nav_order.clone(),
                    last_active_route: String::new(),
                    theme: app_state.theme.clone(),
                    retention_policy: app_state.retention_policy,
                };
                if let Err(e) = crate::storage::store_trait::save_local::<AppState>(
                    account_id.as_bytes(),
                    &local_state,
                )
                .await
                {
                    report_nonfatal(
                        "user.pairing",
                        "Failed to persist app state after pairing",
                        e,
                    );
                }
            }

            let (totp_res, contacts_res, conv_res) = tokio::join!(
                pull_and_merge::<TotpTokenList>(
                    &account_id,
                    &dht_key,
                    &session.dht_secret,
                    &session.keypair
                ),
                pull_and_merge::<ContactList>(
                    &account_id,
                    &dht_key,
                    &session.dht_secret,
                    &session.keypair
                ),
                pull_and_merge::<ConversationIndex>(
                    &account_id,
                    &dht_key,
                    &session.dht_secret,
                    &session.keypair
                ),
            );
            if let Err(e) = totp_res {
                report_nonfatal("user.pairing", "Failed to pull TOTP list after pairing", e);
            }
            if let Err(e) = contacts_res {
                report_nonfatal(
                    "user.pairing",
                    "Failed to pull contact list after pairing",
                    e,
                );
            }
            if let Err(e) = conv_res {
                report_nonfatal(
                    "user.pairing",
                    "Failed to pull conversation index after pairing",
                    e,
                );
            }

            // Eagerly hydrate ALL conversations — pull key rings, manifests,
            // rosters, and message history from DHT before the old device goes offline.
            let result = chat_record::hydrate_all_conversations(
                &account_id,
                &dht_key.to_string(),
                &session.keypair,
                |total| {
                    #[allow(clippy::cast_possible_truncation)]
                    set_hydration_started(total as u32);
                },
                |success| {
                    if success {
                        increment_hydration_completed();
                    } else {
                        increment_hydration_failed();
                    }
                },
            )
            .await;
            if result.timed_out {
                // SAFETY: total/completed bounded by conversation count, well under u32::MAX.
                #[allow(clippy::cast_possible_truncation)]
                let completed =
                    (result.total - result.failed.len()) as u32;
                #[allow(clippy::cast_possible_truncation)]
                set_hydration_timed_out(completed, result.total as u32);
            } else {
                clear_hydration_status();
            }
            if !result.failed.is_empty()
                && let Err(e) = crate::chat::record::store_failed_hydrations(
                    &account_id,
                    &result.failed,
                )
                .await
            {
                report_nonfatal(
                    "user.pairing",
                    "Failed to persist incomplete hydration list",
                    e,
                );
            }

            if let Err(e) = dict_sync::check_and_sync(dht_key, &session.dht_secret).await {
                report_nonfatal("user.pairing", "Dict sync check failed after pairing", e);
            }
            Ok(())
        },
    );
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
    let dht_secret = derive_dht_secret_from_password(password).await?;
    let (profile, security, app_state, pointers) =
        hydrate_identity_profile(&dht_key, &dht_secret).await?;
    let mut user =
        build_local_user(&dht_key, &keypair, &dht_secret, profile, security, pointers).await?;

    if let Some(existing) = load_user(user.username()).await?
        && existing.dht_key() != user.dht_key()
    {
        bail!(
            "A different account with username '{}' already exists on this device. Remove it first to pair this identity.",
            user.username()
        );
    }

    // Eagerly initialise the persistent device ID so it is available for
    // routing and trust decisions on this new device.
    match crate::platform::device_id::device_id().await {
        Ok(dev_id) => user.runtime.device_id = Some(dev_id),
        Err(e) => report_nonfatal("user.pairing", "Failed to initialise device ID", e),
    }

    store_user(&user).await?;
    if remember_me {
        let password_hash = Zeroizing::new(super::auth::hash_for_user(password, &user).await?);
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
