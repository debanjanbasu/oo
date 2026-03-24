//! Authentication helpers: second-factor routing, session signals, and logout.

use crate::{
    helpers::{biometric, spawn},
    models::user::{self, User},
    veilid::{sync_queue::get_sync_queue, veilid_core::cancel_all_watches},
    NETWORK_STATUS,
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

/// Logs out the current user: clears signals, cancels DHT watches, and
/// removes the remembered session.
pub fn log_out() {
    if let Some(user) = USER.with_mut(Option::take) {
        spawn(async move {
            cancel_all_watches().await;
            user::logout(user.username()).await;
        });
    }
    PENDING_USER.with_mut(|p| *p = None);
}

/// Permanently deletes the current user's account and all local data.
/// Clears all global signals, cancels DHT watches, and returns to the login screen.
pub fn delete_current_account() {
    if let Some(user) = USER.with_mut(Option::take) {
        spawn(async move {
            cancel_all_watches().await;
            user::delete_account(user.username()).await;
        });
    }
    PENDING_USER.with_mut(|p| *p = None);
}
