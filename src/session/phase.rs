//! Session phase state machine — single source of truth for auth state.
//!
//! Replaces the old `USER` + `PENDING_USER` dual-signal coordination.
//! `USER` is kept as a derived convenience signal (auto-synced by
//! [`transition`]) so the rest of the codebase can read it unchanged.

use std::sync::Arc;

use dioxus::prelude::*;

use crate::{
    LAST_ACTIVE_ROUTE, NAV_BAR_ITEMS, NETWORK_STATUS, USER,
    chat::{
        conversation,
        invite::{clear_pending_invites, restore_pending_invites_for_current_session},
        signal::publish_local_route,
    },
    components::overlays::deep_link_toast::clear_deep_link_toast,
    helpers::spawn,
    session::epoch as session,
    storage::{
        background_errors::report_nonfatal,
        hydration_status::clear_hydration_status,
        sync_status::{SYNC_STATUS, SyncPhase},
        upgrade_status::clear_upgrade_status,
    },
    sync::queue::{clear_account_deleted, get_sync_queue},
    user::{
        User, apply_pending_admission_effects, clear_pending_admission_effects,
        session_crypto::set_session_crypto,
    },
};

/// The phases a user session moves through.
#[derive(Clone, Default)]
pub enum SessionPhase {
    /// No authenticated user.
    #[default]
    Anonymous,
    /// Credentials verified; awaiting PIN / second-factor.
    PendingSecondFactor(User),
    /// Fully authenticated.
    Authenticated(User),
}

impl SessionPhase {
    /// The user, if any phase holds one.
    pub const fn user(&self) -> Option<&User> {
        match self {
            Self::Anonymous => None,
            Self::PendingSecondFactor(u) | Self::Authenticated(u) => Some(u),
        }
    }

    pub const fn pending_user(&self) -> Option<&User> {
        match self {
            Self::PendingSecondFactor(u) => Some(u),
            _ => None,
        }
    }
}

/// Global session phase signal.
pub static SESSION: GlobalSignal<SessionPhase> = Signal::global(SessionPhase::default);

// ── Transitions ─────────────────────────────────────────────────────────

/// Move to `PendingSecondFactor`. Advances the session epoch.
pub fn enter_second_factor(user: User) {
    session::advance_epoch();
    SESSION.with_mut(|s| *s = SessionPhase::PendingSecondFactor(user));
}

/// Complete admission: install crypto, promote to `Authenticated`,
/// sync `USER` convenience signal, then await any staged post-admission
/// side effects for the winning auth or pairing attempt before returning.
pub async fn complete_admission(user: User) {
    session::advance_epoch();
    // Account deletion installs a queue tombstone keyed by account_id; clear it
    // only when the exact account is intentionally re-admitted.
    clear_account_deleted(user.account_id());

    if let (Some(keypair), Some(secret)) = (&user.runtime.keypair, &user.runtime.dht_secret) {
        set_session_crypto(user.username(), keypair.clone(), secret.clone());
    }

    let admitted = user.clone();

    // Set USER first (derived convenience signal), then transition phase.
    USER.with_mut(|state| *state = Some(user.clone()));
    SESSION.with_mut(|s| *s = SessionPhase::Authenticated(user));

    if let Err(e) = restore_pending_invites_for_current_session().await {
        report_nonfatal(
            "session.phase",
            "Failed to restore pending invites for the admitted account",
            e,
        );
    }

    apply_pending_admission_effects(admitted).await;

    let should_sync = {
        let status = NETWORK_STATUS.peek();
        status.is_attached && status.public_internet_ready
    };
    if should_sync {
        get_sync_queue().notify_enqueue();
    }

    // Publish private route so peers can send signals to this device.
    spawn(async { publish_local_route().await });
}

/// Atomically mutate the authenticated user in both `SESSION` and `USER`.
///
/// Prevents split-brain where `USER` is updated but `SESSION` still holds
/// a stale `User` (or vice versa), which can desync routing decisions in
/// `ActiveRouter`.
pub fn mutate_authenticated_user(f: impl FnOnce(&mut User)) {
    SESSION.with_mut(|s| {
        if let SessionPhase::Authenticated(u) = s {
            f(u);
            USER.with_mut(|opt| {
                if let Some(current) = opt.as_mut() {
                    *current = u.clone();
                }
            });
        }
    });
}

pub fn clear_user_scoped_ui_state() {
    clear_pending_invites();
    clear_deep_link_toast();
    clear_hydration_status();
}

/// Clear the session back to `Anonymous`, wiping all UI signals.
/// Returns the previous user's username (if any).
///
/// Call **after** async cleanup so the scope that spawned the work
/// stays mounted until cleanup finishes.
pub fn clear_session() -> Option<Arc<str>> {
    session::advance_epoch();
    clear_pending_admission_effects();

    let username = USER.with_mut(Option::take).as_ref().map(User::username_arc);
    SESSION.with_mut(|s| *s = SessionPhase::Anonymous);
    NAV_BAR_ITEMS.write().clear();
    *LAST_ACTIVE_ROUTE.write() = String::new();
    conversation::clear_all_meta_entries();
    *SYNC_STATUS.write() = SyncPhase::default();
    clear_user_scoped_ui_state();
    clear_upgrade_status();
    username
}

/// Abandon second-factor (e.g. "use a different account") without
/// full logout cleanup.
pub fn abandon_second_factor() {
    session::advance_epoch();
    clear_pending_admission_effects();
    SESSION.with_mut(|s| *s = SessionPhase::Anonymous);
    clear_user_scoped_ui_state();
}
