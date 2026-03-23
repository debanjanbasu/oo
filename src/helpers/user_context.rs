//! Helper functions for accessing USER signal data without redundant clones.

use dioxus::prelude::ReadableExt;
use veilid_core::KeyPair;

use crate::{models::user::User, USER};

/// Executes a closure with the current user's fields, avoiding redundant reads.
/// Returns `None` if no user is logged in.
#[allow(dead_code)]
pub fn with_user_fields<R>(f: impl FnOnce(&str, Option<&KeyPair>, &str) -> R) -> Option<R> {
    let guard = USER.read();
    let user = guard.as_ref()?;
    Some(f(user.username(), user.keypair.as_ref(), user.dht_key()))
}

/// Executes a closure with the full User reference.
/// Returns `None` if no user is logged in.
#[allow(dead_code)]
pub fn with_user<R>(f: impl FnOnce(&User) -> R) -> Option<R> {
    let guard = USER.read();
    let user = guard.as_ref()?;
    Some(f(user))
}
