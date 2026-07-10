//! Failed hydration tracker persistence and retry flow.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::Semaphore;

use crate::{
    chat::record::hydration::hydrate_conversation, config,
    storage::background_errors::report_nonfatal, veilid::core::parse_record_key,
};

const FAILED_HYDRATION_TABLE: &str = "oo_failed_hydrations";

fn hydration_key(account_id: &str) -> Vec<u8> {
    format!("{account_id}:failed").into_bytes()
}

/// Persist the list of conversation keys that failed to hydrate.
pub async fn store_failed_hydrations(account_id: &str, keys: &[String]) -> Result<()> {
    let payload = keys.join("\n");
    crate::veilid::table_store::store(
        FAILED_HYDRATION_TABLE,
        1,
        0,
        &hydration_key(account_id),
        payload.as_bytes(),
    )
    .await
}

/// Load the list of conversation keys that previously failed to hydrate.
async fn load_failed_hydrations(account_id: &str) -> Result<Vec<String>> {
    let bytes = crate::veilid::table_store::load_opt(
        FAILED_HYDRATION_TABLE,
        1,
        0,
        &hydration_key(account_id),
    )
    .await?;
    let Some(bytes) = bytes else {
        return Ok(Vec::new());
    };
    let text = String::from_utf8(bytes.to_vec()).map_err(|e| {
        report_nonfatal(
            "chat.record",
            "Corrupt failed-hydration tracker (invalid UTF-8)",
            format!("{account_id}: {e}"),
        );
        anyhow::anyhow!("invalid UTF-8 in failed hydration tracker")
    })?;
    Ok(text
        .lines()
        .filter(|line| !line.is_empty())
        .map(String::from)
        .collect())
}

/// Retry hydrating conversations that previously failed.
/// Called on network reconnect. Clears the list if all succeed.
pub async fn retry_failed_hydrations() {
    let Some(ctx) = crate::user::ctx::UserCtx::try_current() else {
        return;
    };
    let Some(ref keypair) = ctx.keypair else {
        return;
    };
    let account_id = ctx.account_id.as_ref();

    let keys = match load_failed_hydrations(account_id).await {
        Ok(keys) if keys.is_empty() => return,
        Ok(keys) => keys,
        Err(error) => {
            report_nonfatal("chat.record", "Failed to load failed hydrations", error);
            return;
        }
    };

    let budget = Arc::new(Semaphore::new(config::chat::MAX_HYDRATE_CONCURRENCY));
    let dht_key = ctx.dht_key.as_ref();
    let mut still_failed = Vec::new();
    for key_str in &keys {
        let Ok(manifest_key) = parse_record_key(key_str) else {
            continue;
        };
        if hydrate_conversation(manifest_key, key_str, account_id, dht_key, keypair, &budget)
            .await
            .is_err()
        {
            still_failed.push(key_str.clone());
        }
    }

    if still_failed.is_empty() {
        crate::nonfatal!(
            "chat.record",
            "Failed to clear hydration list",
            crate::veilid::table_store::delete(
                FAILED_HYDRATION_TABLE,
                1,
                0,
                &hydration_key(account_id),
            )
            .await
        );
    } else {
        crate::nonfatal!(
            "chat.record",
            "Failed to update hydration list",
            store_failed_hydrations(account_id, &still_failed).await
        );
    }
}
