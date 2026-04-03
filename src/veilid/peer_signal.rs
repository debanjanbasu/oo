//! Direct peer-to-peer signaling via Veilid `app_message`.
//!
//! Ephemeral signals (typing, read hints, data nudges) are sent directly
//! to the peer's private route for instant delivery. DHT remains the
//! durable fallback — signals are fire-and-forget accelerators.

use std::{
    str::FromStr,
    sync::OnceLock,
};

use anyhow::{Context, Result, bail};
use dioxus::logger::tracing::{debug, warn};
use tokio::sync::RwLock;
use veilid_core::{RecordKey, RouteBlob, RouteId, Target};

use crate::veilid::core::get_veilid_api;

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
    NewData { conv_key: RecordKey, feed_key: RecordKey },
    /// Invitation to join a new conversation (manifest key).
    ConversationInvite { manifest_key: RecordKey },
    /// Acceptance of a conversation invite. Contains manifest key + joiner's feed key.
    ConversationJoin { manifest_key: RecordKey, feed_key: RecordKey },
}

const TAG_TYPING: u8 = 0x01;
const TAG_STOP_TYPING: u8 = 0x02;
const TAG_READ_UP_TO: u8 = 0x03;
const TAG_NEW_DATA: u8 = 0x04;
const TAG_CONVERSATION_INVITE: u8 = 0x05;
const TAG_CONVERSATION_JOIN: u8 = 0x06;

/// Writes a `RecordKey` as its string representation prefixed by a 1-byte length.
/// This avoids dealing with Veilid's internal typed-key byte layout.
fn key_to_wire(key: &RecordKey) -> Vec<u8> {
    let s = key.to_string();
    let len = u8::try_from(s.len()).unwrap_or(u8::MAX);
    let mut buf = Vec::with_capacity(1 + s.len());
    buf.push(len);
    buf.extend_from_slice(s.as_bytes());
    buf
}

fn key_from_wire(bytes: &[u8]) -> Result<(RecordKey, usize)> {
    if bytes.is_empty() {
        bail!("empty key wire data");
    }
    let len = bytes[0] as usize;
    if bytes.len() < 1 + len {
        bail!("key wire data too short");
    }
    let s = std::str::from_utf8(&bytes[1..=len]).context("invalid key utf8")?;
    let key = RecordKey::from_str(s).map_err(|e| anyhow::anyhow!("invalid record key: {e}"))?;
    Ok((key, 1 + len))
}

impl PeerSignal {
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Typing { conv_key } => {
                let key_wire = key_to_wire(conv_key);
                let mut buf = Vec::with_capacity(1 + key_wire.len());
                buf.push(TAG_TYPING);
                buf.extend(key_wire);
                buf
            }
            Self::StopTyping { conv_key } => {
                let key_wire = key_to_wire(conv_key);
                let mut buf = Vec::with_capacity(1 + key_wire.len());
                buf.push(TAG_STOP_TYPING);
                buf.extend(key_wire);
                buf
            }
            Self::ReadUpTo { conv_key, timestamp } => {
                let key_wire = key_to_wire(conv_key);
                let mut buf = Vec::with_capacity(1 + key_wire.len() + 8);
                buf.push(TAG_READ_UP_TO);
                buf.extend(key_wire);
                buf.extend_from_slice(&timestamp.to_le_bytes());
                buf
            }
            Self::NewData { conv_key, feed_key } => {
                let ck_wire = key_to_wire(conv_key);
                let fk_wire = key_to_wire(feed_key);
                let mut buf = Vec::with_capacity(1 + ck_wire.len() + fk_wire.len());
                buf.push(TAG_NEW_DATA);
                buf.extend(ck_wire);
                buf.extend(fk_wire);
                buf
            }
            Self::ConversationInvite { manifest_key } => {
                let key_wire = key_to_wire(manifest_key);
                let mut buf = Vec::with_capacity(1 + key_wire.len());
                buf.push(TAG_CONVERSATION_INVITE);
                buf.extend(key_wire);
                buf
            }
            Self::ConversationJoin { manifest_key, feed_key } => {
                let mk_wire = key_to_wire(manifest_key);
                let fk_wire = key_to_wire(feed_key);
                let mut buf = Vec::with_capacity(1 + mk_wire.len() + fk_wire.len());
                buf.push(TAG_CONVERSATION_JOIN);
                buf.extend(mk_wire);
                buf.extend(fk_wire);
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
                let (feed_key, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::NewData { conv_key, feed_key })
            }
            TAG_CONVERSATION_INVITE => Ok(Self::ConversationInvite { manifest_key: conv_key }),
            TAG_CONVERSATION_JOIN => {
                let (feed_key, _) = key_from_wire(&bytes[key_end..])?;
                Ok(Self::ConversationJoin { manifest_key: conv_key, feed_key })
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
        if let Some(old) = guard.take()
            && let Err(e) = api.release_private_route(old.route_id)
        {
            warn!("Failed to release old private route: {e}");
        }
    }

    let RouteBlob { route_id, blob } = api.new_private_route().await?;
    debug!("Created private route {route_id}");

    let blob_copy = blob.clone();
    *local_route().write().await = Some(LocalRoute { route_id });
    Ok(blob_copy)
}

/// Releases the current private route (on shutdown/logout).
pub async fn release_local_route() {
    let mut guard = local_route().write().await;
    if let Some(route) = guard.take()
        && let Ok(api) = get_veilid_api().await
        && let Err(e) = api.release_private_route(route.route_id)
    {
        warn!("Failed to release private route on cleanup: {e}");
    }
}

// ── Peer route cache ────────────────────────────────────────────────

/// Cached remote peer route, resolved lazily from DHT.
struct CachedRoute {
    route_id: RouteId,
    fetched_at: u64,
}

static ROUTE_CACHE: OnceLock<RwLock<std::collections::HashMap<String, CachedRoute>>> =
    OnceLock::new();

fn route_cache() -> &'static RwLock<std::collections::HashMap<String, CachedRoute>> {
    ROUTE_CACHE.get_or_init(|| RwLock::new(std::collections::HashMap::new()))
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
}

/// Resolve a peer's route from DHT identity record subkey 5, with caching.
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
    let route_id = match api.import_remote_private_route(blob) {
        Ok(id) => id,
        Err(e) => {
            debug!("Failed to import remote route for {identity_key}: {e}");
            return None;
        }
    };

    route_cache().write().await.insert(
        identity_key.to_string(),
        CachedRoute {
            route_id: route_id.clone(),
            fetched_at: now,
        },
    );

    Some(route_id)
}

// ── DHT route storage (identity record subkey 5) ────────────────────

/// Subkey index for the route blob in the identity DHT record.
pub const SUBKEY_ROUTE: u32 = 5;

/// Writes the local route blob to the user's identity DHT record.
/// Called on attach/reconnect after creating a new private route.
pub async fn publish_route_to_dht(
    dht_key: RecordKey,
    keypair: Option<veilid_core::KeyPair>,
    blob: &[u8],
) -> Result<()> {
    use crate::veilid::{dht_store, sync_manager};

    let ts = crate::helpers::async_utils::now_epoch_millis();
    let mut payload = Vec::with_capacity(8 + blob.len());
    payload.extend_from_slice(&ts.to_le_bytes());
    payload.extend_from_slice(blob);

    sync_manager::with_record(dht_key, keypair, |key| {
        let payload = payload.clone();
        async move { dht_store::store_unencrypted(&key, SUBKEY_ROUTE, &payload).await }
    })
    .await
}

/// Loads a peer's route blob from their identity DHT record subkey 5.
async fn load_route_from_dht(identity_key: &str) -> Option<Vec<u8>> {
    let key = RecordKey::from_str(identity_key).ok()?;
    let api = get_veilid_api().await.ok()?;
    let rc = api.routing_context().ok()?;

    // Open record read-only (no keypair)
    if let Err(e) = rc.open_dht_record(key.clone(), None).await {
        debug!("Failed to open identity record for route fetch: {e}");
        return None;
    }

    let result = rc.get_dht_value(key.clone(), SUBKEY_ROUTE, true).await;
    let _ = rc.close_dht_record(key).await;

    let value = result.ok()??;
    let data = value.data();

    // Payload: [8 bytes timestamp LE][route blob]
    if data.len() <= 8 {
        return None;
    }

    let ts_bytes: [u8; 8] = data[..8].try_into().ok()?;
    let ts = u64::from_le_bytes(ts_bytes);
    let now = crate::helpers::async_utils::now_epoch_millis();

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

    let target = Target::RouteId(route_id);
    match rc.app_message(target, signal.to_bytes()).await {
        Ok(()) => true,
        Err(e) => {
            debug!("Direct signal to {identity_key} failed, evicting route: {e}");
            evict_route(identity_key).await;
            false
        }
    }
}
