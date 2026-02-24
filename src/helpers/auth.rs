//! Authentication helpers: second-factor routing, session signals, and logout.

use crate::{
    helpers::biometric,
    models::user::{self, User},
    PENDING_USER, USER,
};
use dioxus::prelude::*;

/// Attempts biometric verification if enabled and available.
/// Returns `true` (user verified) or `false` (needs PIN gate).
/// Users without security fields or still onboarding skip second-factor entirely.
async fn try_biometric(user: &User) -> bool {
    let has_pin = !user.pin().is_empty();
    let has_bio = user.biometrics_enabled();

    if (!has_pin && !has_bio) || user.needs_onboarding() {
        return true;
    }

    if !has_bio || !biometric::can_check() {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        tokio::task::spawn_blocking(|| biometric::authenticate_user("Verify your identity"))
            .await
            .unwrap_or(false)
    }
    #[cfg(target_arch = "wasm32")]
    {
        biometric::authenticate_user("Verify your identity")
    }
}

/// Routes a credential-verified user through second-factor (biometric or PIN gate).
pub async fn admit_user(user: User) {
    if try_biometric(&user).await {
        USER.with_mut(|state| *state = Some(user));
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
