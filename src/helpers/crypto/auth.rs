//! Authentication helpers: second-factor routing, session signals, and logout.

use crate::{
    helpers::{
        biometric, spawn,
        sync::{sync_status::{SyncPhase, SYNC_STATUS}, upgrade_status::clear_upgrade_status},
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

        let should_sync = {
            let status = NETWORK_STATUS.read();
            status.is_attached && status.public_internet_ready
        };
        if should_sync {
            spawn(async {
                get_sync_queue().await.notify_enqueue();
            });
        }
    } else {
        PENDING_USER.with_mut(|p| *p = Some(user));
    }
}

/// Clears all global UI signals, returning the previous user's username (if any).
///
/// Call this **after** async cleanup so the scope that spawned the work
/// stays mounted until the cleanup finishes.
fn clear_signals() -> Option<String> {
    let username = USER
        .with_mut(Option::take)
        .map(|u| u.username().to_string());
    PENDING_USER.with_mut(|p| *p = None);
    NAV_BAR_ITEMS.write().clear();
    *LAST_ACTIVE_ROUTE.write() = String::new();
    CONVERSATION_META.write().clear();
    *SYNC_STATUS.write() = SyncPhase::default();
    clear_upgrade_status();
    username
}

/// Logs out the current user: cancels DHT watches, removes the remembered
/// session, then clears all global signals.
pub async fn log_out() {
    let username = USER.read().as_ref().map(|u| u.username().to_string());
    cancel_all_watches().await;
    if let Some(ref name) = username {
        user::logout(name).await;
    }
    clear_signals();
}

/// Permanently deletes the current user's account and all local data.
/// Cancels DHT watches, deletes all local data, then clears global signals.
pub async fn delete_current_account() {
    let username = USER.read().as_ref().map(|u| u.username().to_string());
    cancel_all_watches().await;
    if let Some(ref name) = username {
        user::delete_account(name).await;
    }
    clear_signals();
}
