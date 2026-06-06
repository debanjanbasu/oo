//! User-domain crypto helpers: session admission, biometrics, and device pairing.

use std::sync::Arc;

use dioxus::prelude::*;

use crate::{
    chat::{manager::cancel_all_watches, signal as peer_signal},
    session::{
        epoch as session_epoch,
        phase::{self as session_phase, SESSION},
    },
    storage::background_errors::report_nonfatal,
    sync::queue::mark_account_deleted,
    user::{self, User},
    veilid::{core::parse_record_key, store::close_record},
};

pub use crate::session::phase::complete_admission as finalize_admission;

// ── Biometric ────────────────────────────────────────────────────────

#[path = "crypto_biometric.rs"]
pub mod biometric;

// ── Pairing ──────────────────────────────────────────────────────────

#[path = "pairing_crypto.rs"]
mod pairing_crypto;

pub use pairing_crypto::{
    PAIRING_TTL_SECS, PairingError, decrypt_pairing_payload, extract_pairing_payload,
    generate_pairing_payload,
};

/// Determines the second-factor path for a user.
enum SecondFactor {
    /// No second-factor needed (no PIN/biometrics or still onboarding).
    None,
    /// Biometrics enabled and hardware available — attempt Face ID / Touch ID.
    Biometric,
    /// Fall through to PIN gate.
    Pin,
}

fn classify_second_factor(user: &User) -> SecondFactor {
    let has_pin = user.has_pin();
    let has_bio = user.biometrics_enabled();

    if (!has_pin && !has_bio) || user.needs_onboarding() {
        return SecondFactor::None;
    }
    if has_bio && biometric::can_check() {
        return SecondFactor::Biometric;
    }
    SecondFactor::Pin
}

/// Routes a credential-verified user through second-factor (biometric or PIN gate).
/// Also triggers processing of any pending sync operations.
pub async fn admit_user(user: User) {
    let factor = classify_second_factor(&user);

    // A successful password login grants fresh PIN attempts, preventing a
    // permanent lockout loop after prior PIN exhaustion.
    if !matches!(factor, SecondFactor::None) {
        crate::nonfatal!(
            "auth.admit_user",
            "Failed to reset PIN attempts after password auth",
            user::store::clear_pin_attempt_state(user.username()).await
        );
    }

    match factor {
        SecondFactor::None => session_phase::complete_admission(user).await,
        SecondFactor::Pin => session_phase::enter_second_factor(user),
        SecondFactor::Biometric => {
            if biometric::authenticate_async("Verify your identity").await {
                session_phase::complete_admission(user).await;
            } else {
                session_phase::enter_second_factor(user);
            }
        }
    }
}

/// Extracts the username from whichever auth phase is populated.
fn active_username() -> Option<Arc<str>> {
    SESSION.peek().user().map(User::username_arc)
}

/// Extracts both username and account ID from whichever auth phase is populated.
fn active_identity() -> (Option<Arc<str>>, Option<Arc<str>>) {
    SESSION.peek().user().map_or((None, None), |u| {
        (Some(u.username_arc()), Some(u.account_id_arc()))
    })
}

/// Logs out the current user: bumps epoch to cancel in-flight sync,
/// cancels DHT watches, releases routes, removes the remembered
/// session, then clears all global signals.
pub async fn log_out() {
    let username = active_username();
    session_epoch::advance_epoch();
    cancel_all_watches().await;
    peer_signal::release_local_route().await;
    peer_signal::clear_route_cache().await;
    if let Some(ref name) = username {
        user::logout(name).await;
    }
    session_phase::clear_session();
}

/// Permanently deletes the current user's account and all local data.
/// Bumps epoch to cancel in-flight sync, installs a deleted-account queue
/// tombstone so already-loaded ops cannot dispatch after local wipe, closes
/// the identity DHT record, cancels DHT watches, deletes local data, then
/// clears global signals.
pub async fn delete_current_account() {
    let (username, account_id) = active_identity();
    let dht_key = SESSION.peek().user().map(User::dht_key_arc);
    session_epoch::advance_epoch();
    if let Some(ref aid) = account_id {
        mark_account_deleted(aid);
    }
    cancel_all_watches().await;
    peer_signal::release_local_route().await;
    peer_signal::clear_route_cache().await;
    if let Some(ref key_str) = dht_key
        && let Ok(key) = parse_record_key(key_str)
        && let Err(e) = close_record(&key).await
    {
        report_nonfatal("user.crypto", "Failed to close identity DHT record", e);
    }
    if let (Some(ref name), Some(ref aid)) = (username, account_id) {
        user::delete_account(name, aid).await;
    }
    session_phase::clear_session();
}
