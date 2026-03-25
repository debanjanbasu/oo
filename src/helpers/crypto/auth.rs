//! Authentication helpers: second-factor routing, session signals, and logout.

use crate::{
    helpers::{
        biometric, spawn,
        sync::{sync_status::{SyncStatus, SYNC_STATUS}, upgrade_status::clear_upgrade_status},
    },
    models::user::{self, User},
    veilid::{sync_queue::get_sync_queue, veilid_core::cancel_all_watches},
    CONVERSATION_META, LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, NETWORK_STATUS,
    PENDING_USER, USER,
};
use dioxus::prelude::*;

/// Attempts biometric verification if enabled and available.
/// Returns `true` (user verified) or `false` (needs PIN gate).
/// Users without security fields or still onboarding skip second-factor entirely.
async fn try_biometric(user: &User) -> bool {
    let has_pin = user.has_pin();
    let has_bio = user.biometrics_enabled();

    if (!has_pin && !has_bio) || user.needs_onboarding() {
        return true;
    }

    if !has_bio || !biometric::can_check() {
        return false;
    }
    biometric::authenticate_async("Verify your identity").await
}

/// Routes a credential-verified user through second-factor (biometric or PIN gate).
/// Also triggers processing of any pending sync operations.
pub async fn admit_user(user: User) {
    if try_biometric(&user).await {
        USER.with_mut(|state| *state = Some(user));
        
        let status = NETWORK_STATUS.read();
        if status.is_attached && status.public_internet_ready {
            spawn(async {
                get_sync_queue().await.notify_enqueue();
            });
        }
    } else {
        PENDING_USER.with_mut(|p| *p = Some(user));
    }
}

/// Clears the current user from signals, cancels DHT watches, and runs cleanup.
fn clear_user(delete: bool) {
    if let Some(user) = USER.with_mut(Option::take) {
        let username = user.username().to_string();
        spawn(async move {
            cancel_all_watches().await;
            if delete {
                user::delete_account(&username).await;
            } else {
                user::logout(&username).await;
            }
        });
    }
    PENDING_USER.with_mut(|p| *p = None);
    NAV_BAR_ITEMS.write().clear();
    *LAST_ACTIVE_ROUTE.write() = String::new();
    CONVERSATION_META.write().clear();
    *SYNC_STATUS.write() = SyncStatus::default();
    clear_upgrade_status();
}

/// Logs out the current user: clears signals, cancels DHT watches, and
/// removes the remembered session.
pub fn log_out() {
    clear_user(false);
}

/// Permanently deletes the current user's account and all local data.
/// Clears all global signals, cancels DHT watches, and returns to the login screen.
pub fn delete_current_account() {
    clear_user(true);
}
