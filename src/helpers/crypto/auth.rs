//! Authentication helpers: second-factor routing, session signals, and logout.

use std::sync::Arc;

use crate::{
    chat::{manager::cancel_all_watches, signal as peer_signal},
    helpers::{
        biometric,
        session,
        sync::{sync_status::{SyncPhase, SYNC_STATUS}, upgrade_status::clear_upgrade_status},
    },
    models::user::{self, User},
    sync::queue::get_sync_queue,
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
        finalize_admission(user);
    } else {
        // Entering PIN gate is a session transition; invalidate stale tasks.
        session::advance_epoch();
        PENDING_USER.with_mut(|p| *p = Some(user));
    }
}

/// Completes admission after second-factor verification (biometric or PIN).
///
/// Called by `admit_user` on biometric success and by `PinGate` after PIN
/// verification. Advances the session epoch, sets the `USER` signal, clears
/// `PENDING_USER`, and triggers the sync queue.
pub fn finalize_admission(user: User) {
    session::advance_epoch();
    PENDING_USER.with_mut(|p| *p = None);
    USER.with_mut(|state| *state = Some(user));

    let should_sync = {
        let status = NETWORK_STATUS.read();
        status.is_attached && status.public_internet_ready
    };
    if should_sync {
        get_sync_queue().notify_enqueue();
    }
}

/// Clears all global UI signals, returning the previous user's username (if any).
///
/// Call this **after** async cleanup so the scope that spawned the work
/// stays mounted until the cleanup finishes.
fn clear_signals() -> Option<Arc<str>> {
    session::advance_epoch();

    let username = USER
        .with_mut(Option::take)
        .as_ref()
        .map(User::username_arc);
    PENDING_USER.with_mut(|p| *p = None);
    NAV_BAR_ITEMS.write().clear();
    *LAST_ACTIVE_ROUTE.write() = String::new();
    CONVERSATION_META.write().clear();
    *SYNC_STATUS.write() = SyncPhase::default();
    clear_upgrade_status();
    username
}

/// Extracts the username from whichever auth signal is populated.
fn active_username() -> Option<Arc<str>> {
    if let Some(u) = USER.read().as_ref() {
        return Some(u.username_arc());
    }
    PENDING_USER
        .read()
        .as_ref()
        .map(User::username_arc)
}

/// Extracts both username and account ID from whichever auth signal is populated.
fn active_identity() -> (Option<Arc<str>>, Option<Arc<str>>) {
    if let Some(u) = USER.read().as_ref() {
        return (Some(u.username_arc()), Some(u.account_id_arc()));
    }
    if let Some(u) = PENDING_USER.read().as_ref() {
        return (Some(u.username_arc()), Some(u.account_id_arc()));
    }
    (None, None)
}

/// Logs out the current user: cancels DHT watches, releases routes,
/// removes the remembered session, then clears all global signals.
/// Bug #13: reads both `USER` and `PENDING_USER` so logout works from PIN gate.
pub async fn log_out() {
    let username = active_username();
    cancel_all_watches().await;
    peer_signal::release_local_route().await;
    peer_signal::clear_route_cache().await;
    if let Some(ref name) = username {
        user::logout(name).await;
    }
    clear_signals();
}

/// Permanently deletes the current user's account and all local data.
/// Cancels DHT watches, deletes all local data, then clears global signals.
pub async fn delete_current_account() {
    let (username, account_id) = active_identity();
    cancel_all_watches().await;
    if let (Some(ref name), Some(ref aid)) = (username, account_id) {
        user::delete_account(name, aid).await;
    }
    clear_signals();
}
