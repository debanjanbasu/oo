use anyhow::{Context, Result, bail};
use veilid_core::RecordKey;

use crate::{
    storage::background_errors::report_nonfatal,
    veilid::{core::parse_record_key, table_store::Table},
};

const PENDING_INVITE_TABLE: &str = "oo_pending_invites";
const PENDING_INVITE_COLS: u32 = 1;
const PENDING_INVITE_COL: u32 = 0;

#[derive(Debug, Clone)]
pub struct StoredPendingInvite {
    pub manifest_key: RecordKey,
    pub manifest_key_str: String,
    pub inviter_key: RecordKey,
    pub received_at: u64,
}

fn account_prefix(account_id: &str) -> Vec<u8> {
    let mut prefix = Vec::with_capacity(account_id.len() + 1);
    prefix.extend_from_slice(account_id.as_bytes());
    prefix.push(0);
    prefix
}

fn storage_key(account_id: &str, manifest_key_str: &str) -> Vec<u8> {
    let mut key = account_prefix(account_id);
    key.extend_from_slice(manifest_key_str.as_bytes());
    key
}

fn encode_value(inviter_key: &RecordKey, received_at: u64) -> Vec<u8> {
    let inviter_key_str = inviter_key.to_string();
    let received_at_str = received_at.to_string();
    let mut value = Vec::with_capacity(inviter_key_str.len() + received_at_str.len() + 1);
    value.extend_from_slice(inviter_key_str.as_bytes());
    value.push(0);
    value.extend_from_slice(received_at_str.as_bytes());
    value
}

fn decode_value(bytes: &[u8], manifest_key_str: &str) -> Result<(RecordKey, u64)> {
    let Some(split) = bytes.iter().position(|byte| *byte == 0) else {
        bail!("missing invite separator for {manifest_key_str}");
    };
    let inviter_key_str = std::str::from_utf8(&bytes[..split])
        .context("pending invite inviter key was not valid UTF-8")?;
    let inviter_key = parse_record_key(inviter_key_str)
        .map_err(|e| anyhow::anyhow!("invalid inviter key for {manifest_key_str}: {e}"))?;
    let received_at = std::str::from_utf8(&bytes[split + 1..])
        .context("pending invite timestamp was not valid UTF-8")?
        .parse::<u64>()
        .context("pending invite timestamp was not a valid integer")?;
    Ok((inviter_key, received_at))
}

pub async fn store_pending_invite_for_account(
    account_id: &str,
    manifest_key_str: &str,
    inviter_key: &RecordKey,
    received_at: u64,
) -> Result<()> {
    let key = storage_key(account_id, manifest_key_str);
    let table = Table::open(PENDING_INVITE_TABLE, PENDING_INVITE_COLS).await?;
    if table.load_opt(PENDING_INVITE_COL, &key).await?.is_some() {
        return Ok(());
    }
    table
        .store(
            PENDING_INVITE_COL,
            &key,
            &encode_value(inviter_key, received_at),
        )
        .await
}

pub async fn delete_pending_invite_for_account(
    account_id: &str,
    manifest_key_str: &str,
) -> Result<()> {
    Table::open(PENDING_INVITE_TABLE, PENDING_INVITE_COLS)
        .await?
        .delete(
            PENDING_INVITE_COL,
            &storage_key(account_id, manifest_key_str),
        )
        .await
}

pub async fn load_pending_invites_for_account(
    account_id: &str,
) -> Result<Vec<StoredPendingInvite>> {
    let table = Table::open(PENDING_INVITE_TABLE, PENDING_INVITE_COLS).await?;
    let prefix = account_prefix(account_id);
    let mut invites = Vec::new();

    for key in table.raw().get_keys(PENDING_INVITE_COL).await? {
        if !key.starts_with(&prefix) {
            continue;
        }
        let manifest_key_str = match std::str::from_utf8(&key[prefix.len()..]) {
            Ok(key_str) if !key_str.is_empty() => key_str.to_owned(),
            Ok(_) => {
                report_nonfatal(
                    "chat.storage",
                    "Pending invite row had an empty manifest key",
                    format!("account_id={account_id}"),
                );
                continue;
            }
            Err(e) => {
                report_nonfatal(
                    "chat.storage",
                    "Pending invite manifest key was not valid UTF-8",
                    format!("account_id={account_id}: {e}"),
                );
                continue;
            }
        };
        let manifest_key = match parse_record_key(&manifest_key_str) {
            Ok(key) => key,
            Err(e) => {
                report_nonfatal(
                    "chat.storage",
                    "Pending invite manifest key was invalid",
                    format!("account_id={account_id} manifest_key={manifest_key_str}: {e}"),
                );
                continue;
            }
        };
        let Some(value) = table.load_opt(PENDING_INVITE_COL, &key).await? else {
            continue;
        };
        let (inviter_key, received_at) = match decode_value(&value, &manifest_key_str) {
            Ok(decoded) => decoded,
            Err(e) => {
                report_nonfatal(
                    "chat.storage",
                    "Failed to decode pending invite row",
                    format!("account_id={account_id} manifest_key={manifest_key_str}: {e}"),
                );
                continue;
            }
        };
        invites.push(StoredPendingInvite {
            manifest_key,
            manifest_key_str,
            inviter_key,
            received_at,
        });
    }

    invites.sort_by_key(|invite| invite.received_at);
    Ok(invites)
}

pub async fn delete_all_pending_invites_for_account(account_id: &str) -> Result<()> {
    let table = Table::open(PENDING_INVITE_TABLE, PENDING_INVITE_COLS).await?;
    let prefix = account_prefix(account_id);
    let raw = table.raw();

    for key in raw.get_keys(PENDING_INVITE_COL).await? {
        if !key.starts_with(&prefix) {
            continue;
        }
        if let Err(e) = raw.delete(PENDING_INVITE_COL, &key).await {
            report_nonfatal(
                "chat.storage",
                "Failed to delete pending invite row during account cleanup",
                format!("account_id={account_id}: {e}"),
            );
        }
    }

    Ok(())
}
