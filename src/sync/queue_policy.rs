use std::sync::Arc;

use thiserror::Error;

use crate::models::pending_operation::{OpType, PendingOperation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryDecision {
    RetryAt(u64),
    MoveToDeadLetter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RetryableOpError {
    #[error("peer offline or no route")]
    InviteRouteUnavailable,
    #[error("invite awaiting ack")]
    InviteAwaitingAck,
}

pub fn prioritize_ready_ops(ready: &mut [PendingOperation], active_username: Option<&str>) {
    let is_active = |op: &PendingOperation| active_username == Some(op.username.as_ref());
    ready.sort_by(|a, b| {
        is_active(b)
            .cmp(&is_active(a))
            .then(a.scheduled_at.cmp(&b.scheduled_at))
            .then(a.sequence_number.cmp(&b.sequence_number))
    });
}

pub fn retry_decision(
    attempts: u32,
    now: u64,
    max_retries: u8,
    backoff_base_ms: u64,
    max_backoff_ms: u64,
) -> RetryDecision {
    if max_retries > 0 && u32::from(max_retries) <= attempts {
        return RetryDecision::MoveToDeadLetter;
    }

    let delay = (2u64.pow(attempts.min(10)) * backoff_base_ms).min(max_backoff_ms);
    RetryDecision::RetryAt(now + delay)
}

/// Lane key for conflict-free parallel execution.
/// Ops with the same lane key execute serially; different keys execute concurrently.
pub type LaneKey = (Arc<str>, OpFamily, Option<Arc<str>>);

/// Groups op types that share the same DHT record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpFamily {
    Identity,
    Conversation,
    System,
}

pub const fn op_family(op_type: OpType) -> OpFamily {
    match op_type {
        OpType::Profile
        | OpType::Security
        | OpType::ProfileAndSecurity
        | OpType::Pointers
        | OpType::Keypair
        | OpType::ReencryptSubkeys
        | OpType::CreateIdentity
        | OpType::Totp
        | OpType::ChatContacts
        | OpType::Model(_) => OpFamily::Identity,
        OpType::Chat
        | OpType::ConvFeedSync
        | OpType::ConvManifestSync
        | OpType::ConvRosterSync
        | OpType::ConvKeyRingSync
        | OpType::ConvRecordCreate
        | OpType::ConvArchiveSync
        | OpType::ConvInviteSignal => OpFamily::Conversation,
        OpType::AppState | OpType::Directory | OpType::DictPublish => OpFamily::System,
    }
}

pub fn lane_key(op: &PendingOperation) -> LaneKey {
    (
        op.username.clone(),
        op_family(op.op_type),
        op.target_key.as_deref().map(Arc::from),
    )
}

/// Returns `(max_retries, backoff_base_ms, max_backoff_ms)` for the given op type.
/// `max_retries == 0` means retry indefinitely.
pub const fn retry_params(op_type: OpType) -> (u8, u64, u64) {
    // `Keypair` and `ReencryptSubkeys` retry indefinitely so password-change
    // DHT convergence happens on the user's next login even if the queue
    // tried to run while they were logged out. They use the default backoff
    // schedule; `ConvInviteSignal` keeps its longer invite-specific schedule.
    if matches!(op_type, OpType::ConvInviteSignal) {
        return (
            0,
            crate::config::sync::INVITE_BACKOFF_BASE_MS,
            crate::config::sync::INVITE_MAX_BACKOFF_MS,
        );
    }
    if matches!(op_type, OpType::Keypair | OpType::ReencryptSubkeys) {
        return (
            0,
            crate::config::sync::BACKOFF_BASE_MS,
            crate::config::sync::MAX_BACKOFF_MS,
        );
    }
    (
        crate::config::sync::MAX_RETRIES,
        crate::config::sync::BACKOFF_BASE_MS,
        crate::config::sync::MAX_BACKOFF_MS,
    )
}

/// Maximum concurrent lanes executing at once.
pub use crate::config::sync::MAX_CONCURRENT_LANES;
