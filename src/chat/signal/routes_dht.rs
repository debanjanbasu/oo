use std::{cmp::Reverse, sync::Arc};

use anyhow::{Context, Result};
use veilid_core::{KeyPair, RecordKey};

use crate::{
    config,
    helpers::async_utils::now_epoch_millis,
    platform::device_id::device_id,
    storage::background_errors::report_nonfatal,
    veilid::core::parse_record_key,
    veilid::{store, sync_manager},
};

#[derive(Clone)]
pub(super) struct RouteEntry {
    pub(super) device_id: Arc<str>,
    pub(super) timestamp: u64,
    pub(super) blob: Vec<u8>,
}

// Subkey 8 stores per-device route entries.
const SUBKEY_ROUTE: u32 = 8;

fn encode_route_entries(entries: &[RouteEntry]) -> Vec<u8> {
    let count = entries.len();
    let cap: usize = 4 + entries
        .iter()
        .map(|e| 2 + e.device_id.len() + 8 + 4 + e.blob.len())
        .sum::<usize>();
    let mut buf = Vec::with_capacity(cap);
    #[expect(clippy::cast_possible_truncation)]
    buf.extend_from_slice(&(count as u32).to_le_bytes());
    for entry in entries {
        #[expect(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(entry.device_id.len() as u16).to_le_bytes());
        buf.extend_from_slice(entry.device_id.as_bytes());
        buf.extend_from_slice(&entry.timestamp.to_le_bytes());
        #[expect(clippy::cast_possible_truncation)]
        buf.extend_from_slice(&(entry.blob.len() as u32).to_le_bytes());
        buf.extend_from_slice(&entry.blob);
    }
    buf
}

fn decode_route_entries(data: &[u8], source: &str) -> Vec<RouteEntry> {
    let mut entries = Vec::new();
    if data.len() < 4 {
        report_nonfatal(
            "chat.signal",
            "Route blob too short",
            format!("source={source}: blob {} bytes", data.len()),
        );
        return entries;
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if count == 0 || count > config::route::MAX_ENTRIES {
        report_nonfatal(
            "chat.signal",
            "Invalid route entry count",
            format!("source={source}: count={count} blob={} bytes", data.len()),
        );
        return entries;
    }
    let mut pos = 4;
    for _ in 0..count {
        if pos + 2 > data.len() {
            break;
        }
        let id_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        if pos + id_len > data.len() {
            break;
        }
        let device_id = String::from_utf8_lossy(&data[pos..pos + id_len]);
        pos += id_len;
        if pos + 8 > data.len() {
            break;
        }
        let ts_bytes: [u8; 8] = data[pos..pos + 8].try_into().unwrap_or_default();
        let timestamp = u64::from_le_bytes(ts_bytes);
        pos += 8;
        if pos + 4 > data.len() {
            break;
        }
        let blob_len =
            u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + blob_len > data.len() {
            break;
        }
        entries.push(RouteEntry {
            device_id: Arc::from(device_id.as_ref()),
            timestamp,
            blob: data[pos..pos + blob_len].to_vec(),
        });
        pos += blob_len;
    }
    if entries.len() < count {
        report_nonfatal(
            "chat.signal",
            "Route entries truncated",
            format!(
                "source={source}: declared {count} but only decoded {} (blob {} bytes)",
                entries.len(),
                data.len()
            ),
        );
    }
    entries
}

/// Read-modify-write: publish our device route blob in identity subkey 8.
pub(super) async fn publish_route_to_dht(
    dht_key: RecordKey,
    keypair: Option<KeyPair>,
    blob: &[u8],
) -> Result<()> {
    let now = now_epoch_millis();
    let dev_id = device_id().await?;

    sync_manager::with_record(&dht_key, keypair.as_ref(), |key| async move {
        let existing = store::load_unencrypted(&key, SUBKEY_ROUTE, true)
            .await?
            .map_or_else(Vec::new, |data| decode_route_entries(&data, "self-publish"));

        let mut entries: Vec<RouteEntry> = existing
            .into_iter()
            .filter(|e| {
                e.device_id.as_ref() != dev_id.as_ref()
                    && now.saturating_sub(e.timestamp) <= config::route::FRESHNESS_MS
            })
            .collect();

        if entries.len() >= config::route::MAX_ENTRIES - 1 {
            entries.sort_by_key(|e| Reverse(e.timestamp));
            entries.truncate(config::route::MAX_ENTRIES - 1);
        }

        entries.push(RouteEntry {
            device_id: dev_id,
            timestamp: now,
            blob: blob.to_vec(),
        });

        store::store_unencrypted(&key, SUBKEY_ROUTE, encode_route_entries(&entries)).await
    })
    .await
}

/// Load all non-stale route entries for a peer from DHT subkey 8.
pub(super) async fn load_routes_from_dht(identity_key: &str) -> Vec<RouteEntry> {
    let Ok(key) = parse_record_key(identity_key) else {
        return Vec::new();
    };
    let now = now_epoch_millis();

    let data = sync_manager::with_record(&key, None::<&KeyPair>, |k| async move {
        store::load_unencrypted(&k, SUBKEY_ROUTE, true)
            .await?
            .context("route subkey empty")
    })
    .await;

    let Ok(data) = data else {
        return Vec::new();
    };

    decode_route_entries(&data, &format!("peer-load:{identity_key}"))
        .into_iter()
        .filter(|e| now.saturating_sub(e.timestamp) <= config::route::FRESHNESS_MS)
        .collect()
}
