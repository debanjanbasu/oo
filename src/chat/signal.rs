//! Direct peer-to-peer signaling via Veilid `app_message`.
//!
//! Ephemeral signals (typing, read hints, data nudges) are sent directly
//! to the peer's private route for instant delivery. DHT remains the
//! durable fallback — signals are fire-and-forget accelerators.

use std::{
    collections::HashSet,
    str::FromStr,
    sync::OnceLock,
};

use anyhow::{Context, Result, bail};
use dioxus::logger::tracing::warn;
use dioxus::prelude::ReadableExt;
use tokio::sync::RwLock;
use veilid_core::{NodeId, RecordKey, RouteBlob, RouteId, Target, ValueSubkeyRangeSet};

use crate::{
    chat::{
        conversation::ConversationMetaSnapshot,
        invite::handle_conversation_invite,
        manager::is_watched_conversation,
        watcher::handle_conversation_change,
    },
    helpers::spawn,
    veilid::core::get_veilid_api,
    CONVERSATION_META, USER,
};

// ── Signal wire format ──────────────────────────────────────────────

/// Compact binary signal sent via `app_message`. No CRDT, no compression —
/// these are ephemeral hints, not durable data.
///
/// Wire format: `[1 byte tag][N byte conv_key_str][optional payload]`
/// Uses `TryFrom<&[u8]>` for `RecordKey` (typed key = 4 byte kind + 32 byte key).
#[derive(Debug, Clone)]
pub enum PeerSignal {
    /// Remote user started typing in conversation.
    Typing { conv_key: RecordKey },
    /// Remote user stopped typing.
    StopTyping { conv_key: RecordKey },
    /// Remote user read messages up to `timestamp`.
    ReadUpTo { conv_key: RecordKey, timestamp: u64 },
    /// New data written to conversation DHT record — pull immediately.
    NewData { conv_key: RecordKey, member_subkey: u32 },
    /// Invitation to join a new conversation. Includes inviter's identity key
    /// so the recipient can derive the DH conversation secret before reading.
    ConversationInvite { manifest_key: RecordKey, inviter_key: RecordKey },
}

const TAG_TYPING: u8 = 0x01;
const TAG_STOP_TYPING: u8 = 0x02;
const TAG_READ_UP_TO: u8 = 0x03;
const TAG_NEW_DATA: u8 = 0x04;
const TAG_CONVERSATION_INVITE: u8 = 0x05;

/// Fixed size of a `RecordKey` on the wire: 4 bytes kind + 32 bytes value.
const KEY_WIRE_LEN: usize = 4 + 32;

/// Writes a `RecordKey` as 36 fixed bytes: `[4B kind][32B key]`.
fn key_to_wire(buf: &mut Vec<u8>, key: &RecordKey) {
    buf.extend_from_slice(key.kind().bytes());
    buf.extend_from_slice(key.ref_value().ref_key().as_ref());
}

fn key_from_wire(bytes: &[u8]) -> Result<(RecordKey, usize)> {
    if bytes.len() < KEY_WIRE_LEN {
        bail!("key wire data too short: {} < {KEY_WIRE_LEN}", bytes.len());
    }
    Ok((
        RecordKey::new(
            veilid_core::CryptoKind::from(<[u8; 4]>::try_from(&bytes[..4])?),
            veilid_core::BareRecordKey::new(
                veilid_core::BareOpaqueRecordKey::from(&bytes[4..KEY_WIRE_LEN]),
                None,
            ),
        ),
        KEY_WIRE_LEN,
    ))
}

impl PeerSignal {
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Typing { conv_key } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN);
                buf.push(TAG_TYPING);
                key_to_wire(&mut buf, conv_key);
                buf
            }
            Self::StopTyping { conv_key } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN);
                buf.push(TAG_STOP_TYPING);
                key_to_wire(&mut buf, conv_key);
                buf
            }
            Self::ReadUpTo { conv_key, timestamp } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN + 8);
                buf.push(TAG_READ_UP_TO);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&timestamp.to_le_bytes());
                buf
            }
            Self::NewData { conv_key, member_subkey } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN + 4);
                buf.push(TAG_NEW_DATA);
                key_to_wire(&mut buf, conv_key);
                buf.extend_from_slice(&member_subkey.to_le_bytes());
                buf
            }
            Self::ConversationInvite { manifest_key, inviter_key } => {
                let mut buf = Vec::with_capacity(1 + KEY_WIRE_LEN * 2);
                buf.push(TAG_CONVERSATION_INVITE);
                key_to_wire(&mut buf, manifest_key);
                key_to_wire(&mut buf, inviter_key);
                buf
            }
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 2 {
            bail!("signal too short: {} bytes", bytes.len());
        }
        let tag = bytes[0];
        let (conv_key, key_end) = key_from_wire(&bytes[1..])?;
        let key_end = key_end + 1; // offset past tag byte

        match tag {
            TAG_TYPING => Ok(Self::Typing { conv_key }),
            TAG_STOP_TYPING => Ok(Self::StopTyping { conv_key }),
            TAG_READ_UP_TO => {
                if bytes.len() < key_end + 8 {
                    bail!("ReadUpTo signal too short");
                }
                let ts_bytes: [u8; 8] = bytes[key_end..key_end + 8]
                    .try_into()
                    .context("timestamp bytes")?;
                Ok(Self::ReadUpTo {
                    conv_key,
                    timestamp: u64::from_le_bytes(ts_bytes),
                })
            }
            TAG_NEW_DATA => {
                if bytes.len() < key_end + 4 {
                    bail!("NewData signal too short");
                }
                let subkey_bytes: [u8; 4] = bytes[key_end..key_end + 4]
                    .try_into()
                    .context("member_subkey bytes")?;
                Ok(Self::NewData {
                    conv_key,
                    member_subkey: u32::from_le_bytes(subkey_bytes),
                })
            }
            TAG_CONVERSATION_INVITE => {
                let (inviter_key, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::ConversationInvite { manifest_key: conv_key, inviter_key })
            }
            _ => bail!("unknown signal tag: {tag:#x}"),
        }
    }
}

// ── Local route management ──────────────────────────────────────────

/// Our own private route for receiving direct signals.
struct LocalRoute {
    route_id: RouteId,
}

static LOCAL_ROUTE: OnceLock<RwLock<Option<LocalRoute>>> = OnceLock::new();

fn local_route() -> &'static RwLock<Option<LocalRoute>> {
    LOCAL_ROUTE.get_or_init(|| RwLock::new(None))
}

/// Creates a new private route and caches it. Called on attach/reconnect.
/// Returns the route blob for publishing to DHT.
pub async fn create_local_route() -> Result<Vec<u8>> {
    let api = get_veilid_api().await?;

    // Release old route if any
    {
        let mut guard = local_route().write().await;
        if let Some(old) = guard.take() {
            let _ = api.release_private_route(old.route_id);
        }
    }

    let RouteBlob { route_id, blob } = api.new_private_route().await?;

    *local_route().write().await = Some(LocalRoute { route_id });
    Ok(blob)
}

/// Releases the current private route (on shutdown/logout).
pub async fn release_local_route() {
    let mut guard = local_route().write().await;
    if let Some(route) = guard.take()
        && let Ok(api) = get_veilid_api().await
    {
        let _ = api.release_private_route(route.route_id);
    }
}

// ── Peer route cache ────────────────────────────────────────────────

/// Cached remote peer route, resolved lazily from DHT.
struct CachedRoute {
    route_id: RouteId,
    fetched_at: u64,
}

#[derive(Default)]
struct TypingMeta {
    by_peer: HashSet<String>,
    last_updated: u64,
}

static ROUTE_CACHE: OnceLock<RwLock<std::collections::HashMap<String, CachedRoute>>> =
    OnceLock::new();
static TYPING_META: OnceLock<RwLock<std::collections::HashMap<String, TypingMeta>>> =
    OnceLock::new();

fn route_cache() -> &'static RwLock<std::collections::HashMap<String, CachedRoute>> {
    ROUTE_CACHE.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}

fn typing_meta() -> &'static RwLock<std::collections::HashMap<String, TypingMeta>> {
    TYPING_META.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
}

/// Evict a cached route (on send failure or logout).
pub async fn evict_route(identity_key: &str) {
    let mut cache = route_cache().write().await;
    if let Some(old) = cache.remove(identity_key)
        && let Ok(api) = get_veilid_api().await
    {
        let _ = api.release_private_route(old.route_id);
    }
}

/// Clear all cached peer routes (on logout).
pub async fn clear_route_cache() {
    let mut cache = route_cache().write().await;
    if let Ok(api) = get_veilid_api().await {
        for (_, route) in cache.drain() {
            let _ = api.release_private_route(route.route_id);
        }
    }
    typing_meta().write().await.clear();
}

/// Resolve a peer's route from DHT identity record subkey 8, with caching.
/// Returns `None` if the peer has no published route.
async fn resolve_peer_route(identity_key: &str) -> Option<RouteId> {
    let now = crate::helpers::async_utils::now_epoch_millis();

    // Check cache (routes valid for 5 minutes)
    {
        let cache = route_cache().read().await;
        if let Some(cached) = cache.get(identity_key)
            && now.saturating_sub(cached.fetched_at) < 300_000
        {
            return Some(cached.route_id.clone());
        }
    }

    // Fetch from DHT
    let blob = load_route_from_dht(identity_key).await?;

    let api = get_veilid_api().await.ok()?;
    let route_id = api.import_remote_private_route(blob).ok()?;

    route_cache().write().await.insert(
        identity_key.to_string(),
        CachedRoute {
            route_id: route_id.clone(),
            fetched_at: now,
        },
    );

    Some(route_id)
}

// ── DHT route storage (identity record subkey 8) ────────────────────

/// Subkey index for the route blob in the identity DHT record.
pub const SUBKEY_ROUTE: u32 = 8;

/// Writes the local route blob to the user's identity DHT record.
/// Called on attach/reconnect after creating a new private route.
pub async fn publish_route_to_dht(
    dht_key: RecordKey,
    keypair: Option<veilid_core::KeyPair>,
    blob: &[u8],
) -> Result<()> {
    use crate::veilid::{store, sync_manager};

    let ts = crate::helpers::async_utils::now_epoch_millis();
    let mut payload = Vec::with_capacity(8 + blob.len());
    payload.extend_from_slice(&ts.to_le_bytes());
    payload.extend_from_slice(blob);

    sync_manager::with_record(dht_key, keypair, |key| {
        async move { store::store_unencrypted(&key, SUBKEY_ROUTE, payload).await }
    })
    .await
}

/// Loads a peer's route blob from their identity DHT record subkey 8.
///
/// Uses `sync_manager::with_record` to guarantee the record is closed even
/// if the read fails or the task is cancelled.
async fn load_route_from_dht(identity_key: &str) -> Option<Vec<u8>> {
    use crate::veilid::sync_manager;

    let key = RecordKey::from_str(identity_key).ok()?;
    let now = crate::helpers::async_utils::now_epoch_millis();

    let data = sync_manager::with_record(key, None, |k| async move {
        let api = get_veilid_api().await?;
        let rc = api.routing_context()?;
        let value = rc
            .get_dht_value(k, SUBKEY_ROUTE, true)
            .await?
            .context("route subkey empty")?;
        Ok::<_, anyhow::Error>(value.data().to_vec())
    })
    .await
    .ok()?;

    // Payload: [8 bytes timestamp LE][route blob]
    if data.len() <= 8 {
        return None;
    }

    let ts_bytes: [u8; 8] = data[..8].try_into().ok()?;
    let ts = u64::from_le_bytes(ts_bytes);

    // Discard routes older than 10 minutes
    if now.saturating_sub(ts) > 600_000 {
        return None;
    }

    Some(data[8..].to_vec())
}

// ── Send helpers ────────────────────────────────────────────────────

/// Sends a signal directly to a peer via their private route.
/// Returns `true` if delivered, `false` if no route or send failed.
pub async fn send_signal(identity_key: &str, signal: &PeerSignal) -> bool {
    let Some(route_id) = resolve_peer_route(identity_key).await else {
        return false;
    };

    let Ok(api) = get_veilid_api().await else {
        return false;
    };

    let Ok(rc) = api.routing_context() else {
        return false;
    };

    if rc
        .app_message(Target::RouteId(route_id), signal.to_bytes())
        .await
        .is_ok()
    {
        return true;
    }
    evict_route(identity_key).await;
    false
}

// ── Route publishing ───────────────────────────────────────────────

/// Creates a private route and publishes it to the user's identity DHT record.
pub async fn publish_local_route() {
    let Ok(blob) = create_local_route().await else {
        return;
    };

    let (dht_key, keypair) = {
        let guard = USER.read();
        let Some(user) = guard.as_ref() else {
            return;
        };
        if user.dht_key().is_empty() {
            return;
        }
        let Ok(key) = RecordKey::from_str(user.dht_key()) else {
            return;
        };
        (key, user.runtime.keypair.clone())
    };

    if let Err(e) = publish_route_to_dht(dht_key, keypair, &blob).await {
        warn!("Failed to publish route to DHT: {e}");
    }
}

fn increment_typing_snapshot(key: String, now: u64) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(key)
            .or_insert_with(ConversationMetaSnapshot::default);
        entry.typing_at = now;
        entry.typers_count = entry.typers_count.saturating_add(1);
    });
}

fn set_typing_snapshot(key: String, now: u64, typers_count: u32) {
    CONVERSATION_META.with_mut(|map| {
        let entry = map
            .entry(key)
            .or_insert_with(ConversationMetaSnapshot::default);
        entry.typing_at = if typers_count == 0 { 0 } else { now };
        entry.typers_count = typers_count;
    });
}

fn decrement_typing_snapshot(key: &str) {
    CONVERSATION_META.with_mut(|map| {
        if let Some(entry) = map.get_mut(key) {
            entry.typers_count = entry.typers_count.saturating_sub(1);
            if entry.typers_count == 0 {
                entry.typing_at = 0;
            }
        }
    });
}

async fn apply_typing_from_peer(key: String, peer: String, now: u64) {
    let mut typing = typing_meta().write().await;
    let typers_count = {
        let meta = typing.entry(key.clone()).or_default();
        meta.by_peer.insert(peer);
        meta.last_updated = now;
        u32::try_from(meta.by_peer.len()).unwrap_or(u32::MAX)
    };
    drop(typing);
    set_typing_snapshot(key, now, typers_count);
}

async fn clear_typing_from_peer(key: String, peer: String, now: u64) {
    let mut typing = typing_meta().write().await;
    let (known_peer_set, typers_count, should_remove) = if let Some(meta) = typing.get_mut(&key) {
        meta.by_peer.remove(&peer);
        meta.last_updated = now;
        let count = u32::try_from(meta.by_peer.len()).unwrap_or(u32::MAX);
        (true, count, meta.by_peer.is_empty())
    } else {
        (false, 0, false)
    };
    if should_remove {
        typing.remove(&key);
    }
    drop(typing);
    if known_peer_set {
        set_typing_snapshot(key, now, typers_count);
    } else {
        decrement_typing_snapshot(&key);
    }
}

fn handle_typing_signal(conv_key: &RecordKey, source_identity: Option<String>) {
    let key = conv_key.to_string();
    if !is_watched_conversation(&key) {
        return;
    }
    let now = crate::helpers::async_utils::now_epoch_millis();
    if let Some(peer) = source_identity {
        spawn(async move {
            apply_typing_from_peer(key, peer, now).await;
        });
    } else {
        spawn(async move {
            increment_typing_snapshot(key, now);
        });
    }
}

fn handle_stop_typing_signal(conv_key: &RecordKey, source_identity: Option<String>) {
    let key = conv_key.to_string();
    let now = crate::helpers::async_utils::now_epoch_millis();
    if let Some(peer) = source_identity {
        spawn(async move {
            clear_typing_from_peer(key, peer, now).await;
        });
    } else {
        spawn(async move {
            decrement_typing_snapshot(&key);
        });
    }
}

// ── Incoming dispatch ──────────────────────────────────────────────

/// Handles an incoming `AppMessage` by parsing it as a `PeerSignal` and
/// dispatching to the appropriate handler.
pub fn handle_app_message(message: &[u8], source_key: Option<&NodeId>) {
    let source_identity = source_key.map(ToString::to_string);
    let Ok(signal) = PeerSignal::from_bytes(message) else {
        return;
    };

    match signal {
        PeerSignal::Typing { conv_key } => {
            handle_typing_signal(&conv_key, source_identity);
        }
        PeerSignal::StopTyping { conv_key } => {
            handle_stop_typing_signal(&conv_key, source_identity);
        }
        PeerSignal::ReadUpTo { conv_key, timestamp } => {
            spawn(async move {
                CONVERSATION_META.with_mut(|map| {
                    if let Some(entry) = map.get_mut(&conv_key.to_string())
                        && timestamp > entry.read_up_to
                    {
                        entry.read_up_to = timestamp;
                        entry.read_at = crate::helpers::async_utils::now_epoch_millis();
                    }
                });
            });
        }
        PeerSignal::NewData { conv_key, member_subkey } => {
            let conv_key_str = conv_key.to_string();
            spawn(async move {
                handle_conversation_change(
                    conv_key_str,
                    ValueSubkeyRangeSet::single(member_subkey),
                    crate::helpers::session::current_epoch(),
                )
                .await;
            });
        }
        PeerSignal::ConversationInvite { manifest_key, inviter_key } => {
            let epoch = crate::helpers::session::current_epoch();
            let manifest_key_str = manifest_key.to_string();
            spawn(async move {
                if !crate::helpers::session::is_current(epoch) {
                    return;
                }
                if let Err(e) = handle_conversation_invite(
                    manifest_key,
                    &manifest_key_str,
                    inviter_key,
                )
                .await
                {
                    warn!("Failed to handle conversation invite: {e}");
                }
            });
        }
    }
}
