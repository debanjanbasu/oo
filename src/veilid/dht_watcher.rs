//! DHT ValueChange watcher for real-time pull synchronization.
//!
//! Listens for Veilid DHT value changes and pulls updated data from remote devices.

use std::str::FromStr;

use anyhow::anyhow;
use dioxus::logger::tracing::info;
use dioxus::prelude::ReadableExt;
use veilid_core::{RecordKey, SharedSecret, VeilidValueChange};

use crate::{
    components::sync_toast::show_sync_toast,
    helpers::sync_status::refresh_sync_status,
    models::{
        sync::{SyncAppState, SyncProfile, SyncSecurity},
        totp::TotpTokenList,
    },
    user,
    veilid::dht_sync,
    USER,
};

pub async fn handle_dht_change(change: VeilidValueChange) {
    let (username, user_key) = {
        let user_guard = USER.read();
        let Some(user) = user_guard.as_ref() else {
            return;
        };

        if user.dht_key().is_empty() {
            return;
        }

        let Ok(user_key) = RecordKey::from_str(user.dht_key()) else {
            return;
        };

        if change.key != user_key {
            return;
        }

        (user.username().to_string(), user_key)
    };

    #[cfg(debug_assertions)]
    info!("DHT value changed for user, pulling changes");

    let secret = match user::dht_secret_for_username(&username).await {
        Some(s) => s,
        None => {
            #[cfg(debug_assertions)]
            info!("No DHT secret available for pull");
            return;
        }
    };

    let result = dht_sync::sync_from_dht(user_key.clone(), &secret).await;

    match result {
        Ok((profile, security, app_state)) => {
            let user_changed = merge_and_notify(&username, profile, security, app_state).await;

            let totp_changed = pull_totp(&username, user_key, &secret).await;

            if user_changed || totp_changed {
                refresh_sync_status().await;
                show_sync_toast("Updated from another device");
            }
        }
        Err(e) => {
            #[cfg(debug_assertions)]
            info!("Failed to pull from DHT: {e}");
        }
    }
}

async fn pull_totp(username: &str, dht_key: RecordKey, secret: &SharedSecret) -> bool {
    let remote_tokens = match TotpTokenList::load_from_dht(dht_key, secret).await {
        Ok(t) => t,
        Err(_) => return false,
    };

    let mut local_tokens = match TotpTokenList::load(username).await {
        Ok(t) => t,
        Err(_) => return false,
    };

    let original_len = local_tokens.tokens.len();
    local_tokens.merge(&remote_tokens);

    if local_tokens.tokens.len() != original_len {
        if let Err(e) = local_tokens.save(username).await {
            #[cfg(debug_assertions)]
            info!("Failed to save merged TOTP tokens: {e}");
            return false;
        }
        return true;
    }

    false
}

async fn merge_and_notify(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
    _app_state: SyncAppState,
) -> bool {
    let user_guard = USER.read();
    let Some(user) = user_guard.as_ref() else {
        return false;
    };

    let mut changed = false;

    if user.dob_yyyymmdd() != profile.dob || user.terms_accepted() != profile.terms_accepted {
        changed = true;
    }

    let pin_hash_str = String::from_utf8_lossy(&security.pin_hash).to_string();
    if user.pin_hash() != pin_hash_str || user.biometrics_enabled() != security.biometrics_enabled {
        changed = true;
    }

    drop(user_guard);

    if changed {
        #[cfg(debug_assertions)]
        info!("Merged changes from remote device");

        if let Err(e) = update_local_user(username, profile, security).await {
            #[cfg(debug_assertions)]
            info!("Failed to update local user: {e}");
        }
    }

    changed
}

async fn update_local_user(
    username: &str,
    profile: SyncProfile,
    security: SyncSecurity,
) -> anyhow::Result<()> {
    let mut user = user::load_user(username)
        .await?
        .ok_or_else(|| anyhow!("User not found"))?;

    user.set_dob(profile.dob);
    user.set_terms_accepted(profile.terms_accepted);
    user.set_pin_hash(&String::from_utf8_lossy(&security.pin_hash));
    user.set_biometrics_enabled(security.biometrics_enabled);

    user::store::store_user_bytes(username, &user.to_packed_capnp()?).await?;

    USER.write().replace(user);

    Ok(())
}
