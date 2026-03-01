//! Generic sync utilities for DHT operations.
//!
//! Provides reusable helpers for synchronizing data across devices.
//! Specific sync logic should live alongside the items being synced.

use crate::helpers::async_utils::timeout;
use crate::veilid::dht_store;
use anyhow::{Context, Result};
use dioxus::logger::tracing::warn;
use std::time::Duration;
use veilid_core::{KeyPair, RecordKey};

/// Default timeout for DHT operations (30 seconds).
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Opens a DHT record, runs `f`, then always closes it — even on error or timeout.
pub async fn with_record<F, Fut, T>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    f: F,
) -> Result<T>
where
    F: FnOnce(RecordKey) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    with_record_timeout(key, keypair, DEFAULT_TIMEOUT, f).await
}

/// Opens a DHT record with custom timeout, runs `f`, then always closes it.
pub async fn with_record_timeout<F, Fut, T>(
    key: RecordKey,
    keypair: Option<KeyPair>,
    duration: Duration,
    f: F,
) -> Result<T>
where
    F: FnOnce(RecordKey) -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let _ = dht_store::open_record(key.clone(), keypair).await?;

    let result = timeout(duration, f(key.clone())).await;

    if let Err(e) = dht_store::close_record(key).await {
        warn!("failed to close DHT record: {:?}", e);
    }

    match result {
        Ok(Ok(t)) => Ok(t),
        Ok(Err(e)) => Err(e),
        Err(e) => Err(anyhow::anyhow!("{}", e)),
    }
}

/// Writes data to a subkey with automatic record management.
pub async fn write_subkey(
    key: RecordKey,
    keypair: Option<KeyPair>,
    subkey: u32,
    data: &[u8],
    secret: &veilid_core::SharedSecret,
) -> Result<()> {
    with_record(key, keypair, |k| async move { dht_store::store(k, subkey, data, secret).await }).await
}

/// Reads data from a subkey with automatic record management.
pub async fn read_subkey(
    key: RecordKey,
    subkey: u32,
    secret: &veilid_core::SharedSecret,
) -> Result<Vec<u8>> {
    with_record(key, None, |k| async move {
        dht_store::load_opt(k, subkey, secret, true)
            .await?
            .context("Subkey not found on DHT")
    })
    .await
}
