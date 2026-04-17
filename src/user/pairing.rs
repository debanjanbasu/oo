use super::{
    User,
    auth::{
        RememberedSessionEffect, apply_remembered_session_effect, build_remembered_session_effect,
        encrypt_keypair,
    },
    generate_account_id, load_user,
    session_crypto::get_session_crypto,
    store_user,
};
use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    helpers::encryption::derive_dht_secret_from_password,
    models::{app_state::AppState, totp::TotpTokenList},
    session::epoch::SessionGuard,
    storage::{
        background_errors::{report_nonfatal, spawn_report},
        hydration_status::{
            clear_hydration_status, increment_hydration_completed, increment_hydration_failed,
            set_hydration_started, set_hydration_timed_out,
        },
        store_trait::pull_and_merge,
    },
    user::record as identity_record,
    user::sync_models::{SyncAppState, SyncPointers, SyncProfile, SyncSecurity},
    veilid::dict_sync,
};
use anyhow::Result;
use dioxus::logger::tracing::warn;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use veilid_core::{KeyPair, RecordKey, SharedSecret};

type HydratedIdentity = (SyncProfile, SyncSecurity, SyncAppState, SyncPointers);

#[derive(Debug, thiserror::Error)]
pub enum NewDeviceLoginError {
    #[error(
        "A different local account already uses username '{0}'. Remove that local account before pairing this identity on this device."
    )]
    ConflictingLocalUser(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

struct PendingDeviceLogin {
    username: Arc<str>,
    admission_id: u64,
    dht_key: RecordKey,
    app_state: SyncAppState,
    remember_effect: RememberedSessionEffect,
}

static PENDING_DEVICE_LOGIN: LazyLock<Mutex<Option<PendingDeviceLogin>>> =
    LazyLock::new(|| Mutex::new(None));

fn pending_device_login_slot() -> MutexGuard<'static, Option<PendingDeviceLogin>> {
    match PENDING_DEVICE_LOGIN.lock() {
        Ok(slot) => slot,
        Err(e) => {
            warn!("pending device login lock poisoned, recovering");
            e.into_inner()
        }
    }
}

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
                let completed = result.succeeded as u32;
                #[allow(clippy::cast_possible_truncation)]
                set_hydration_timed_out(completed, result.total as u32);
            } else {
                clear_hydration_status();
            }
            if !result.failed.is_empty()
                && let Err(e) =
                    crate::chat::record::store_failed_hydrations(&account_id, &result.failed).await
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

/// Prepares a local user from a pairing payload (DHT key + keypair + password).
///
/// Pulls identity from DHT, re-encrypts the keypair with the provided password,
/// and returns the local snapshot plus hydration context. Callers must only
/// persist/admit the result after confirming the originating UI attempt is
/// still current.
pub async fn new_device_login(
    dht_key: veilid_core::RecordKey,
    keypair: KeyPair,
    password: &str,
) -> std::result::Result<(User, RecordKey, SyncAppState), NewDeviceLoginError> {
    let dht_secret = derive_dht_secret_from_password(password)
        .await
        .map_err(NewDeviceLoginError::from)?;
    let (profile, security, app_state, pointers) = hydrate_identity_profile(&dht_key, &dht_secret)
        .await
        .map_err(NewDeviceLoginError::from)?;
    let mut user = build_local_user(&dht_key, &keypair, &dht_secret, profile, security, pointers)
        .await
        .map_err(NewDeviceLoginError::from)?;

    if let Some(existing) = load_user(user.username())
        .await
        .map_err(NewDeviceLoginError::from)?
    {
        if existing.dht_key() == user.dht_key() {
            user.identity.account_id = existing.account_id_arc();
        } else {
            return Err(NewDeviceLoginError::ConflictingLocalUser(
                user.username().to_owned(),
            ));
        }
    }

    // Eagerly initialise the persistent device ID so it is available for
    // routing and trust decisions on this new device.
    match crate::platform::device_id::device_id().await {
        Ok(dev_id) => user.runtime.device_id = Some(dev_id),
        Err(e) => report_nonfatal("user.pairing", "Failed to initialise device ID", e),
    }
    user.runtime.dht_secret = Some(dht_secret);

    Ok((user, dht_key, app_state))
}

/// Stages the local commit for a prepared paired user.
///
/// The actual `store_user` write, remember-me persistence, and post-pairing
/// hydration kickoff are deferred until the same admission attempt reaches
/// full authenticated state.
pub async fn stage_device_login(
    user: &mut User,
    dht_key: RecordKey,
    app_state: SyncAppState,
    password: &str,
    remember_me: bool,
) {
    let admission_id = super::next_admission_id();
    let remember_effect = build_remembered_session_effect(password, remember_me).await;
    user.runtime.admission_id = Some(admission_id);
    let mut slot = pending_device_login_slot();
    *slot = Some(PendingDeviceLogin {
        username: user.username_arc(),
        admission_id,
        dht_key,
        app_state,
        remember_effect,
    });
}

pub(super) fn clear_pending_device_login() {
    let mut slot = pending_device_login_slot();
    *slot = None;
}

pub(super) async fn apply_pending_device_login(user: &User, guard: &SessionGuard) {
    if !super::authenticated_admission_matches(user, guard) {
        return;
    }
    let pending = {
        let mut slot = pending_device_login_slot();
        match slot.as_ref() {
            Some(pending)
                if pending.username.as_ref() == user.username()
                    && Some(pending.admission_id) == user.runtime.admission_id =>
            {
                slot.take()
            }
            _ => None,
        }
    };
    let Some(PendingDeviceLogin {
        dht_key,
        app_state,
        remember_effect,
        ..
    }) = pending
    else {
        return;
    };

    if let Err(e) = store_user(user).await {
        report_nonfatal("user.pairing", "Failed to store paired user locally", e);
        return;
    }

    apply_remembered_session_effect(user, remember_effect, guard).await;
    if !super::authenticated_admission_matches(user, guard) {
        return;
    }
    post_pairing_hydration(
        user.username().to_string(),
        user.account_id().to_string(),
        dht_key,
        app_state,
    );
}
