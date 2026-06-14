//! User domain — authentication, identity, credentials, and DHT sync.
//!
//! Consolidates user-related code into a single domain module following
//! the `chat/` pattern.
//!
//! # Dual-Format Architecture
//!
//! User data exists in two parallel representations:
//!
//! | Layer | Format | Purpose |
//! |-------|--------|---------|
//! | **Local storage** | Cap'n Proto (`User` struct) | Fast local reads, keyed by username |
//! | **DHT sync** | Automerge (`SyncProfile`, `SyncSecurity`) | CRDT merge across devices |
//!
//! This is architecturally intentional: autosurgeon requires `String` fields
//! for `Reconcile`/`Hydrate`, while local storage uses `Arc<str>` for cheap
//! cloning. The `From<&User>` impls on `SyncProfile`/`SyncSecurity` bridge
//! the two representations.
//!
//! # Relationship to `CrdtModel`
//!
//! Unlike `TotpTokenList`, `ContactList`, and `ConversationIndex`, the `User`
//! model does **not** implement `CrdtModel`. This is because:
//! - User records are keyed by username (not account ID)
//! - The keypair blob requires AEAD encryption (not generic compression)
//! - Multi-device pairing has unique hydration flows
//!
//! Instead, [`mutate_user`] provides equivalent concurrency safety (load →
//! lock → mutate → save) for the bespoke User storage path.
//!
//! Passwords are hashed via Veilid's crypto API with an app-level pepper. The
//! hash is then used to derive a shared secret that encrypts/decrypts the
//! user's Veilid `KeyPair` using AEAD.

use std::{
    fmt::Write,
    sync::{
        LazyLock, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result};
use dioxus::logger::tracing::warn;

use crate::{
    session::epoch::SessionGuard,
    storage::background_errors::{ErrorSeverity, report_nonfatal_with_severity},
    storage::migration::{enqueue_stale_rewrite, migrate_and_unpack},
};

/// Obtains the cached sync crypto system guard.
macro_rules! crypto {
    ($binding:ident) => {
        let $binding = crate::helpers::encryption::get_cached_crypto_system().await?;
    };
}

// ── Admission staging slots (shared by auth + pairing) ─────────────────

type PendingSlot<T> = LazyLock<Mutex<Option<T>>>;

fn pending_slot_guard<T>(
    slot: &'static PendingSlot<T>,
    slot_name: &'static str,
) -> MutexGuard<'static, Option<T>> {
    match slot.lock() {
        Ok(guard) => guard,
        Err(error) => {
            warn!("{slot_name} lock poisoned, recovering");
            error.into_inner()
        }
    }
}

fn stage_pending<T>(slot: &'static PendingSlot<T>, slot_name: &'static str, value: T) {
    *pending_slot_guard(slot, slot_name) = Some(value);
}

fn clear_pending<T>(slot: &'static PendingSlot<T>, slot_name: &'static str) {
    *pending_slot_guard(slot, slot_name) = None;
}

fn take_pending_if<T>(
    slot: &'static PendingSlot<T>,
    slot_name: &'static str,
    predicate: impl FnOnce(&T) -> bool,
) -> Option<T> {
    let mut guard = pending_slot_guard(slot, slot_name);
    if guard.as_ref().is_some_and(predicate) {
        guard.take()
    } else {
        None
    }
}

mod auth;
#[path = "crypto_biometric.rs"]
pub mod biometric;
pub mod ctx;
pub mod identity_context;
mod model;
mod pairing;
#[path = "pairing_crypto.rs"]
mod pairing_crypto;
pub mod password;
pub mod record;
pub mod session_crypto;
pub mod store;
pub mod sync_models;
pub mod sync_ops;
pub mod validation;
pub mod watcher;

// Re-export model types so `crate::user::User` etc. still resolve.
pub use model::{EncryptedKeypair, User};
use model::{NONCE_LEN, USER_SCHEMA_VERSION, USER_TYPE_NAME};

// Re-export public API
pub use auth::{
    AuthOutcome, admit_user, check_credentials, delete_account, delete_current_account,
    hydrate_remembered_user, log_out, logout, signup, stage_local_auth,
    update_biometrics, update_dob, update_onboarding, update_security, verify_password,
};
pub use pairing::{NewDeviceLoginError, new_device_login, stage_device_login};
pub use pairing_crypto::{
    PAIRING_TTL_SECS, PairingError, decrypt_pairing_payload, extract_pairing_payload,
    generate_pairing_payload,
};
pub use password::verify_pin;
pub use session_crypto::get_session_crypto;
pub use sync_ops::dht_secret_for_username;

// Re-export finalize_admission (was previously in crypto.rs)
pub use crate::session::phase::complete_admission as finalize_admission;

static NEXT_ADMISSION_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_admission_id() -> u64 {
    NEXT_ADMISSION_ID.fetch_add(1, Ordering::Relaxed)
}

pub fn clear_pending_admission_effects() {
    auth::clear_pending_local_auth();
    pairing::clear_pending_device_login();
}

/// Applies staged admission effects (remember-me, pairing) for the user being admitted.
///
/// Called from `complete_admission` BEFORE setting `USER`/`SESSION` signals to avoid
/// component-scoped task cancellation: setting those signals triggers router navigation
/// which unmounts the login component and drops its spawned tasks.
///
/// Uses epoch-only guard (SESSION is not yet set at call time).
pub async fn apply_pending_admission_effects(user: &User, guard: &SessionGuard) {
    if !guard.is_current() {
        return;
    }
    auth::apply_pending_local_auth(user, guard).await;
    if !guard.is_current() {
        return;
    }
    pairing::apply_pending_device_login(user, guard).await;
}

pub async fn load_guest_theme_opt() -> Result<Option<String>> {
    store::load_guest_theme_opt().await
}

pub async fn store_guest_theme(theme: &str) -> Result<()> {
    store::store_guest_theme(theme).await
}

/// Loads a user from local storage by username.
///
/// Load a user or fail with a "user not found" error.
pub async fn require_user(username: &str) -> Result<User> {
    load_user(username)
        .await?
        .context(format!("User not found: {username}"))
}

pub async fn load_user(username: &str) -> Result<Option<User>> {
    let Some(bytes) = store::load_user_bytes_opt(username).await? else {
        return Ok(None);
    };

    let (_, preview_version) = User::from_packed_capnp(&bytes)?;
    if preview_version > USER_SCHEMA_VERSION {
        crate::nonfatal!("user.mod", "Failed to quarantine user blob", store::quarantine_user_blob(username, &bytes).await);
        report_nonfatal_with_severity(
            "user.mod",
            ErrorSeverity::ActionRequired,
            "Quarantined incompatible local user snapshot",
            format!("{username}: schema_version={preview_version} supported={USER_SCHEMA_VERSION}"),
        );
        return Ok(None);
    }

    let (user, version) = migrate_and_unpack(
        USER_TYPE_NAME,
        USER_SCHEMA_VERSION,
        &bytes,
        User::from_packed_capnp,
    )?;
    if version < USER_SCHEMA_VERSION {
        enqueue_stale_rewrite(
            store::USER_TABLE,
            store::USER_TABLE_COLS,
            0,
            username.as_bytes().to_vec(),
            user.to_packed_capnp()?,
            USER_TYPE_NAME,
        );
    }
    Ok(Some(user))
}

/// Generates a new account ID: 16 random bytes from Veilid crypto, hex-encoded (32 chars).
pub fn generate_account_id(crypto: &(impl veilid_core::CryptoSystem + ?Sized)) -> String {
    let nonce = crypto.random_nonce();
    let bytes = nonce.bytes();
    let mut hex = String::with_capacity(32);
    for &b in &bytes[..16] {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Delegates to [`store::store_user`].
async fn store_user(user: &User) -> Result<()> {
    store::store_user(user).await
}

/// Load, lock, mutate, and save a user by username.
///
/// Mirrors [`sync::mutate::mutate`] but for the bespoke `User` storage
/// (Cap'n Proto in `oo_users`, keyed by username). Provides the same
/// concurrency safety via [`lock_store`].
///
/// The closure receives `&mut User` and returns an arbitrary value.
/// If it succeeds, the user is re-persisted to local storage.
pub async fn mutate_user<R>(username: &str, f: impl FnOnce(&mut User) -> Result<R>) -> Result<R> {
    let _guard = crate::helpers::store_lock::lock_store(username.as_bytes()).await;
    let mut user = require_user(username).await?;
    let result = f(&mut user)?;
    store_user(&user).await?;
    Ok(result)
}

// Re-export change_password at the module level
pub use password::change_password;
