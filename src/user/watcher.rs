//! Identity-related DHT change handling.
//!
//! Dispatches incoming `ValueChange` events: chat watchers for manifest/feed
//! records, identity pull for the user's own DHT record.

use anyhow::anyhow;
use dioxus::prelude::ReadableExt;
use veilid_core::{KeyPair, RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    USER,
    chat::{
        contact::ContactList, conversation::ConversationIndex, manager::is_watched_conversation,
        watcher as chat_watcher,
    },
    components::report_overlay_error,
    helpers::{
        session,
        sync::{
            background_errors::report_nonfatal, merge_under_lock::merge_under_lock,
            store_trait::pull_and_merge, sync_status::refresh_sync_status,
        },
    },
    identity::models::{SyncProfile, SyncSecurity},
    models::totp::TotpTokenList,
    user,
    veilid::core::parse_record_key,
    veilid::dict_sync,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
    let guard = session::SessionGuard::capture();
    let change_key_str = change.key.to_string();

    if is_watched_conversation(&change_key_str) {
        chat_watcher::handle_conversation_change(
            change_key_str,
            change.subkeys,
            session::current_epoch(),
        )
        .await;
        return;
    }

    let (username, account_id, user_key, keypair) = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };

        if user.dht_key().is_empty() {
            return;
        }

        let Ok(user_key) = parse_record_key(user.dht_key()) else {
            return;
        };

        if change.key != user_key {
            return;
        }

        (
            user.username_arc(),
            user.account_id_arc(),
            user_key,
            user.runtime.keypair.clone(),
        )
    };

    let Some(secret) = user::dht_secret_for_username(&username).await else {
        return;
    };

    let result = super::record::sync_from_dht(user_key.clone(), &secret).await;

    // Discard if session changed during async pull
    if !guard.is_current() {
        return;
    }

    match result {
        Ok((profile, security, _app_state, pointers)) => {
            // Cache remote pointers so child record resolution uses fresh data
            crate::helpers::session_phase::mutate_authenticated_user(|user| {
                user.set_sync_pointers(pointers);
            });

            let user_changed = merge_and_notify(&username, profile, security, &guard).await;

            let Some(kp) = keypair.as_ref() else {
                if user_changed {
                    refresh_sync_status().await;
                }
                return;
            };

            let any_child_changed =
                pull_identity_children(&account_id, &user_key, &secret, kp).await;

            if let Err(e) = dict_sync::check_and_sync(user_key, &secret).await {
                report_nonfatal("identity.watcher", "Dict sync check failed", e);
                report_overlay_error(
                    "identity.watcher",
                    "Dictionary sync check failed. Compression sync may be stale.",
                );
            }

            if user_changed || any_child_changed {
                refresh_sync_status().await;
            }
        }
        Err(e) => {
            report_nonfatal("identity.watcher", "Failed to pull identity from DHT", e);
            report_overlay_error(
                "identity.watcher",
                "Could not refresh identity from network. Data may be outdated.",
            );
        }
    }
}

async fn pull_identity_children(
    account_id: &str,
    user_key: &RecordKey,
    secret: &SharedSecret,
    keypair: &KeyPair,
) -> bool {
    let (totp_res, chat_res, contacts_res) = tokio::join!(
        pull_and_merge::<TotpTokenList>(account_id, user_key, secret, keypair),
        pull_and_merge::<ConversationIndex>(account_id, user_key, secret, keypair),
        pull_and_merge::<ContactList>(account_id, user_key, secret, keypair),
    );
    if let Err(e) = &totp_res {
        report_nonfatal("identity.watcher", "Failed to pull TOTP child record", e);
        report_overlay_error(
            "identity.watcher",
            "Failed to refresh authenticator entries from network.",
        );
    }
    if let Err(e) = &chat_res {
        report_nonfatal(
            "identity.watcher",
            "Failed to pull conversation index child record",
            e,
        );
        report_overlay_error(
            "identity.watcher",
            "Failed to refresh conversation index from network.",
        );
    }
    if let Err(e) = &contacts_res {
        report_nonfatal(
            "identity.watcher",
            "Failed to pull contacts child record",
            e,
        );
        report_overlay_error(
            "identity.watcher",
            "Failed to refresh contacts from network.",
        );
    }
    totp_res.unwrap_or(false) || chat_res.unwrap_or(false) || contacts_res.unwrap_or(false)
}

async fn merge_and_notify(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    guard: &session::SessionGuard,
) -> bool {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return false;
    };

    let dht_pin_hash = &security.pin_hash;
    let changed = user.dob_yyyymmdd() != profile.dob
        || user.terms_accepted() != profile.terms_accepted
        || user.pin_hash() != *dht_pin_hash
        || user.biometrics_enabled() != security.biometrics_enabled;

    drop(user_guard);

    if changed && let Err(e) = update_local_user(username, profile, security, guard).await {
        report_nonfatal(
            "identity.watcher",
            "Failed to update local user after identity sync",
            e,
        );
        report_overlay_error(
            "identity.watcher",
            "Failed to update local account snapshot after sync.",
        );
    }

    changed
}

async fn update_local_user(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    guard: &session::SessionGuard,
) -> anyhow::Result<()> {
    let Some(()) = merge_under_lock(
        username.as_bytes(),
        || async {
            user::load_user(username)
                .await?
                .ok_or_else(|| anyhow!("User not found"))
        },
        |local| {
            local.set_dob(profile.dob);
            local.set_terms_accepted(profile.terms_accepted);
            local.set_pin_hash(&security.pin_hash);
            local.set_biometrics_enabled(security.biometrics_enabled);
            Some(())
        },
        |updated| async move {
            let bytes = updated.to_packed_capnp()?;
            user::store::store_user_bytes(username, &bytes).await
        },
    )
    .await?
    else {
        return Ok(());
    };

    let username = username.to_string();
    let dob = profile.dob;
    let terms_accepted = profile.terms_accepted;
    let pin_hash = security.pin_hash;
    let biometrics_enabled = security.biometrics_enabled;

    let _committed = guard.commit(move || {
        crate::helpers::session_phase::mutate_authenticated_user(|user| {
            if user.username() == username.as_str() {
                user.set_dob(dob);
                user.set_terms_accepted(terms_accepted);
                user.set_pin_hash(pin_hash);
                user.set_biometrics_enabled(biometrics_enabled);
            }
        });
    });

    Ok(())
}
