//! Sync queue for offline-first synchronization operations.
//!
//! Maintains a drain-loop that batches pending operations from `TableDB`,
//! executes them against the DHT, and handles retry/failed-state transitions.
//! A background processor wakes on `Notify` to drain the queue whenever
//! new operations are enqueued or the network comes back online.

use std::{
    str::{self, FromStr},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::OnceLock,
};

use anyhow::{anyhow, Context};
use dioxus::prelude::ReadableExt;
use dioxus::logger::tracing::{debug, warn};
use tokio::sync::{Notify, OnceCell};
use veilid_core::{bytes::Bytes, BareSharedSecret, Nonce, RecordKey, SharedSecret, VALID_CRYPTO_KINDS};

use crate::{
    chat::{contact::ContactList, conversation::ConversationIndex, record as chat_record},
    helpers::{
        async_utils::{now_epoch_millis, sleep_ms},
        encryption::crypto_system,
        spawn,
        sync_status::{mark_sync_processing_finished, mark_sync_processing_started, refresh_sync_status},
    },
    identity::{
        context::IdentityContext,
        models::{SyncProfile, SyncSecurity},
        record as identity_record,
    },
    models::{
        app_state::AppState,
        pending_operation::{OpType, PendingOperation},
        totp::TotpTokenList,
        user::{self, get_session_crypto},
    },
    sync::pending_ops,
    NETWORK_STATUS, USER,
};

/// Guard that resets `IS_PROCESSING` flag on drop (panic-safe).
struct ProcessingGuard;

impl Drop for ProcessingGuard {
    fn drop(&mut self) {
        IS_PROCESSING.store(false, Ordering::SeqCst);
        mark_sync_processing_finished();
        spawn(async {
            refresh_sync_status().await;
        });
    }
}

pub struct SyncQueue {
    recheck: AtomicBool,
    notify: OnceLock<Notify>,
    next_wake_ms: AtomicU64,
}

impl SyncQueue {
    pub const fn new() -> Self {
        Self {
            recheck: AtomicBool::new(false),
            notify: OnceLock::new(),
            next_wake_ms: AtomicU64::new(0),
        }
    }

    fn notify(&self) -> &Notify {
        self.notify.get_or_init(Notify::new)
    }

    fn schedule_wake_if_earlier(&self, scheduled_at: u64) {
        let mut current = self.next_wake_ms.load(Ordering::SeqCst);
        loop {
            if current != 0 && current <= scheduled_at {
                return;
            }
            match self.next_wake_ms.compare_exchange(
                current,
                scheduled_at,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => {
                    let delay = scheduled_at.saturating_sub(now_epoch_millis());
                    spawn(async move {
                        sleep_ms(delay).await;
                        if let Some(queue) = SYNC_QUEUE.get() {
                            let loaded = queue.next_wake_ms.load(Ordering::SeqCst);
                            if loaded == scheduled_at
                                && queue
                                    .next_wake_ms
                                    .compare_exchange(loaded, 0, Ordering::SeqCst, Ordering::SeqCst)
                                    .is_ok()
                            {
                                queue.notify().notify_one();
                            }
                        }
                    });
                    return;
                }
                Err(observed) => current = observed,
            }
        }
    }

    pub async fn process_queue(&self) {
        let (is_attached, public_internet_ready) = {
            let status = NETWORK_STATUS.read();
            (status.is_attached, status.public_internet_ready)
        };
        if !should_process_queue(is_attached, public_internet_ready) {
            refresh_sync_status().await;
            return;
        }

        if IS_PROCESSING.swap(true, Ordering::SeqCst) {
            return;
        }

        let _guard = ProcessingGuard;
        mark_sync_processing_started();
        refresh_sync_status().await;

        let ops = pending_ops::list_pending().await.unwrap_or_default();
        for mut op in ops {
            let now = now_epoch_millis();
            if op.scheduled_at > now {
                // All remaining ops are also in the future (sorted by scheduled_at).
                // Schedule a wake for the earliest future op so it isn't forgotten.
                self.schedule_wake_if_earlier(op.scheduled_at);
                break;
            }

            if let Err(e) = self.execute_operation(&op).await {
                warn!("Sync operation failed for {} ({:?}): {e:#}", op.username, op.op_type);

                // If this op was squashed while executing, don't persist stale error state
                if !pending_ops::is_current(&op).await {
                    debug!("Skipping squashed op {} ({:?}) for {}", op.id, op.op_type, op.username);
                    continue;
                }

                op.attempts += 1;
                op.last_error = e.to_string();

                let backoff_time = now_epoch_millis();
                if u32::from(pending_ops::MAX_RETRIES) <= op.attempts {
                    if let Err(e) = pending_ops::move_to_dead_letter(op).await {
                        warn!("Failed to move op to dead letter: {e}");
                    }
                } else {
                    let delay = (2u64.pow(op.attempts.min(10)) * 1000).min(3_600_000);
                    op.scheduled_at = backoff_time + delay;
                    if let Err(e) = pending_ops::update_op(op.clone()).await {
                        warn!("Failed to update op backoff: {e}");
                    }
                    self.schedule_wake_if_earlier(op.scheduled_at);
                }
                continue;
            }

            if let Err(e) = pending_ops::remove(op.id).await {
                warn!("Failed to remove completed op: {e}");
            }
            debug!("Sync operation completed: {:?} for {}", op.op_type, op.username);
        }
        // Guard drops here, auto-resets is_processing
    }

    pub fn notify_enqueue(&self) {
        self.recheck.store(true, Ordering::SeqCst);
        self.notify().notify_one();
    }

    pub async fn execute_operation(&self, op: &PendingOperation) -> anyhow::Result<()> {
        // Special cases that don't need IdentityContext
        match op.op_type {
            OpType::AppState => return Ok(()),
            OpType::Directory => return self.sync_directory(op).await,
            OpType::CreateIdentity => return self.create_identity(op).await,
            _ => {}
        }

        let ctx = IdentityContext::for_user(&op.username).await?;

        match op.op_type {
            OpType::Profile => ctx.sync_subkey::<SyncProfile>().await,
            OpType::Security => ctx.sync_subkey::<SyncSecurity>().await,
            OpType::ProfileAndSecurity => ctx.sync_profile_and_security().await,
            OpType::Pointers => ctx.sync_pointers(&op.payload).await,
            OpType::Totp => ctx.sync_child::<TotpTokenList>().await,
            OpType::Chat => ctx.sync_child::<ConversationIndex>().await,
            OpType::ChatContacts => ctx.sync_child::<ContactList>().await,
            OpType::Keypair => ctx.write_keypair().await,
            OpType::ReencryptSubkeys => self.reencrypt_subkeys(op, &ctx).await,
            OpType::DictPublish => ctx.publish_dicts().await,
            OpType::ConvFeedSync => chat_record::sync_conv_feed(op, &ctx).await,
            OpType::ConvManifestSync => chat_record::sync_conv_manifest(op, &ctx).await,
            OpType::ConvRosterSync => chat_record::sync_conv_roster(op, &ctx).await,
            OpType::ConvKeyRingSync => chat_record::sync_conv_key_ring(op, &ctx).await,
            OpType::AppState | OpType::Directory | OpType::CreateIdentity => unreachable!(),
        }
    }

    async fn sync_directory(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let payload_str = str::from_utf8(&op.payload).context("Invalid directory payload")?;
        let identity_key = RecordKey::from_str(payload_str)
            .map_err(|e| anyhow!("Invalid identity key: {e}"))?;
        identity_record::create_directory_entry(&op.username, &identity_key).await
    }

    /// Re-encrypts all AEAD-encrypted subkeys with the new password-derived secret.
    /// The payload contains the old secret encrypted with the new secret (nonce + ciphertext)
    /// to avoid storing key material in plaintext in the persistent queue.
    async fn reencrypt_subkeys(&self, op: &PendingOperation, ctx: &IdentityContext) -> anyhow::Result<()> {
        crypto_system!(crypto);
        let nonce_len = crypto.nonce_length();
        if op.payload.len() <= nonce_len {
            return Err(anyhow!("Invalid encrypted old secret payload length"));
        }
        // Decrypt the old secret: payload = nonce || encrypt_aead(old_secret_bytes)
        let nonce = Nonce::new(&op.payload[..nonce_len]);
        let old_secret_bytes = crypto
            .decrypt_aead(&op.payload[nonce_len..], &nonce, &ctx.secret, None)
            .map_err(|e| anyhow!("Failed to decrypt old secret from payload: {e}"))?;
        if old_secret_bytes.len() != 32 {
            return Err(anyhow!("Decrypted old secret has invalid length"));
        }
        let old_secret = SharedSecret::new(VALID_CRYPTO_KINDS[0], BareSharedSecret::new(&old_secret_bytes));
        identity_record::reencrypt_subkeys(&ctx.key, &old_secret, &ctx.secret, &ctx.user).await
    }

    /// Creates the DHT identity record for a user with no `dht_key` yet.
    /// This is the first operation after onboarding — everything else depends on it.
    /// Idempotent: if `dht_key` is already set (e.g. from a partial prior run), skips creation.
    async fn create_identity(&self, op: &PendingOperation) -> anyhow::Result<()> {
        let user = user::load_user(&op.username).await?
            .ok_or_else(|| anyhow!("User not found"))?;

        // Idempotent: if dht_key already set from a prior run, identity exists
        if !user.dht_key().is_empty() {
            return Ok(());
        }

        let Some(secret) = user::dht_secret_for_username(&op.username).await else {
            return Err(anyhow!("No DHT secret available"));
        };

        // Keypair isn't persisted — get it from session crypto (set during signup)
        let mut user = user;
        if let Some(session) = get_session_crypto(&op.username) {
            user.keypair = Some(session.keypair.clone());
        }
        if user.keypair.is_none() {
            return Err(anyhow!("No keypair available for identity creation"));
        }

        // On retry, the payload contains the provisioned RecordKey from the prior run.
        // Empty payload means first attempt — must NOT parse (RecordKey::from_str("")
        // succeeds in Veilid, returning a default/empty key that later fails validation).
        let key_from_payload = if op.payload.is_empty() {
            None
        } else {
            str::from_utf8(&op.payload)
                .ok()
                .and_then(|s| RecordKey::from_str(s).ok())
        };

        // Serialize user bytes BEFORE network calls — if this fails, no new DHT record created
        let app_state = AppState::default();
        let mut created_new_identity = false;
        let dht_key = if let Some(key) = key_from_payload {
            key
        } else {
            created_new_identity = true;
            let key = identity_record::create_identity_record(&user, &app_state, &secret).await?;
            let mut updated_op = op.clone();
            updated_op.payload = Bytes::copy_from_slice(key.to_string().as_bytes());
            if let Err(e) = pending_ops::update_op(updated_op).await {
                warn!("Failed to persist create-identity provisional key payload: {e}");
            }
            key
        };

        user.set_dht_key(&dht_key.to_string());
        let user_bytes = user.to_packed_capnp()?;

        // Persist dht_key to local storage. On failure, DHT record exists but is orphaned.
        if let Err(e) = user::store::store_user_bytes(&op.username, &user_bytes).await {
            warn!(
                "DHT identity {} created but local persist failed — \
                 DHT record is orphaned and will not be retried: {e}",
                dht_key
            );
            return Err(e);
        }

        // Update in-memory USER signal so the app sees the new dht_key immediately
        USER.with_mut(|u| {
            if let Some(current) = u
                && current.username() == op.username.as_ref()
            {
                current.set_dht_key(&dht_key.to_string());
            }
        });

        // Create directory entry so other users can find this identity
        if let Err(e) = identity_record::create_directory_entry(&op.username, &dht_key).await {
            if created_new_identity {
                return Err(e);
            }
            warn!(
                "Directory entry creation failed for existing identity key {}: {e}",
                dht_key
            );
        }

        // Profile and security subkeys are already written by
        // create_identity_record — no need to enqueue redundant sync ops.
        // Enqueueing them immediately caused AEAD decryption failures on WASM
        // because force_refresh reads could return stale network data before
        // the just-created record had propagated.

        Ok(())
    }
}

pub fn start_background_processor() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    spawn(async move {
        let queue = get_sync_queue().await;
        loop {
            queue.notify().notified().await;
            // Drain loop: keep processing while new work arrived during the last run.
            // The `recheck` flag is set by `notify_enqueue` when we're mid-drain.
            loop {
                queue.recheck.store(false, Ordering::SeqCst);
                queue.process_queue().await;
                if !queue.recheck.load(Ordering::SeqCst) {
                    break;
                }
            }
        }
    });
}

impl Default for SyncQueue {
    fn default() -> Self {
        Self::new()
    }
}

static SYNC_QUEUE: OnceCell<SyncQueue> = OnceCell::const_new();
static IS_PROCESSING: AtomicBool = AtomicBool::new(false);

pub async fn get_sync_queue() -> &'static SyncQueue {
    SYNC_QUEUE.get_or_init(|| async { SyncQueue::new() }).await
}

/// Notifies the background sync processor that new work is available.
pub fn notify_sync() {
    if let Some(queue) = SYNC_QUEUE.get() {
        queue.notify_enqueue();
    }
}

const fn should_process_queue(is_attached: bool, public_internet_ready: bool) -> bool {
    is_attached && public_internet_ready
}
