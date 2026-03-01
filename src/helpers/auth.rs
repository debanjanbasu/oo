//! Authentication helpers: second-factor routing, session signals, and logout.

use crate::{
    helpers::biometric,
    models::user::{self, User},
    veilid::sync_queue::get_sync_queue,
    NETWORK_STATUS,
    PENDING_USER, USER,
};
use dioxus::prelude::*;
use dioxus::prelude::ReadableExt;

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
                let queue = get_sync_queue().await;
                queue.process_queue().await;
            });
        }
    } else {
        PENDING_USER.with_mut(|p| *p = Some(user));
    }
}

/// Logs out the current user: clears signals and removes the remembered session.
pub fn log_out() {
    if let Some(user) = USER.with_mut(Option::take) {
        let username = user.username().to_string();
        spawn(async move {
            user::logout(&username).await;
        });
    }
    PENDING_USER.with_mut(|p| *p = None);
}
