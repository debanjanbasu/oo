//! Authentication components: login, PIN gate, device pairing.

mod attempt_controller;
mod hooks;
pub mod login_signup;
pub mod pairing;
pub mod pin_gate;

use crate::user::clear_pending_admission_effects;

pub use attempt_controller::{LatestAttemptController, use_latest_attempt_controller};
pub use hooks::use_countdown;

/// Returns `true` when an in-flight admission attempt has been superseded
/// (the session is no longer current), after clearing any staged admission
/// effects. Pass the result of the caller's `is_current()` check; callers
/// should `return` early when this returns `true`.
pub fn admission_superseded(is_current: bool) -> bool {
    if is_current {
        return false;
    }
    clear_pending_admission_effects();
    true
}
