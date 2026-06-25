use anyhow::{Context, Result};

use crate::{
    chat::feed::ArchiveIndex,
    compression::codec::CompressionDomain,
    storage::{
        automerge::from_automerge,
        background_errors::report_nonfatal,
    },
    user::ctx::{user_keypair, user_secret},
    veilid::{core::parse_record_key, sync_manager, table_store::Table},
};

use crate::chat::storage::storage_key;

const PENDING_ARCHIVE_TABLE: &str = "oo_pending_archives";
const PENDING_ARCHIVE_COLS: u32 = 1;
const PENDING_ARCHIVE_COL: u32 = 0;

#[derive(Debug, Clone)]
pub struct StoredPendingArchive {
    pub target_key_str: String,
    pub archive_key_str: String,
}

fn encode_value(archive_key_str: &str) -> Vec<u8> {
    archive_key_str.as_bytes().to_vec()
}

fn decode_value(bytes: &[u8]) -> Result<String> {
    String::from_utf8(bytes.to_vec()).context("pending archive value was not valid UTF-8")
}

pub async fn store_pending_archive_for_account(
    account_id: &str,
    target_key_str: &str,
    archive_key_str: &str,
) -> Result<()> {
    let key = storage_key(account_id, target_key_str);
    let table = Table::open(PENDING_ARCHIVE_TABLE, PENDING_ARCHIVE_COLS).await?;
    if table.load_opt(PENDING_ARCHIVE_COL, &key).await?.is_some() {
        return Ok(());
    }
    table
        .store(PENDING_ARCHIVE_COL, &key, &encode_value(archive_key_str))
        .await
}

pub async fn load_pending_archive_for_account(
    account_id: &str,
    target_key_str: &str,
) -> Result<Option<String>> {
    let key = storage_key(account_id, target_key_str);
    let table = Table::open(PENDING_ARCHIVE_TABLE, PENDING_ARCHIVE_COLS).await?;
    match table.load_opt(PENDING_ARCHIVE_COL, &key).await? {
        Some(bytes) => Ok(Some(decode_value(&bytes)?)),
        None => Ok(None),
    }
}

pub async fn delete_pending_archive_for_account(
    account_id: &str,
    target_key_str: &str,
) -> Result<()> {
    Table::open(PENDING_ARCHIVE_TABLE, PENDING_ARCHIVE_COLS)
        .await?
        .delete(PENDING_ARCHIVE_COL, &storage_key(account_id, target_key_str))
        .await
}

async fn load_archive_index_for_verification(
    archive_key: veilid_core::RecordKey,
    keypair: veilid_core::KeyPair,
) -> Result<ArchiveIndex> {
    sync_manager::with_record(&archive_key, Some(&keypair), |key| {
        let secret = match user_secret() {
            Some(s) => s,
            None => {
                return Box::pin(async { anyhow::Result::Ok(ArchiveIndex::default()) });
            }
        };
        let secret_clone = secret.clone();
        Box::pin(async move {
            let index_bytes = crate::veilid::store::load_opt(
                &key,
                0,
                &secret_clone,
                false,
                CompressionDomain::Structured,
            )
            .await?;
            index_bytes.map_or_else(
                || Ok(ArchiveIndex::default()),
                |b| from_automerge::<ArchiveIndex>(&b).map_err(Into::into),
            )
        })
    })
    .await
}

pub async fn verify_pending_archive(archive_key_str: &str) -> bool {
    let Ok(archive_key) = parse_record_key(archive_key_str) else {
        return false;
    };
    let Some(keypair) = user_keypair() else {
        return false;
    };
    match load_archive_index_for_verification(archive_key, keypair).await {
        Ok(_) => true,
        Err(e) => {
            report_nonfatal(
                "chat.record",
                "Corrupt pending archive, will create new one",
                e,
            );
            false
        }
    }
}

pub async fn get_or_create_archive_key(
    account_id: &str,
    target_key_str: &str,
) -> Result<(Option<String>, bool)> {
    let pending = load_pending_archive_for_account(account_id, target_key_str).await?;
    if let Some(pending_key) = pending {
        if verify_pending_archive(&pending_key).await {
            return Ok((Some(pending_key), false));
        }
    }
    let new_archive_key = crate::chat::record::feed_sync::feed_sync_archive::create_archive_record_for_rotation().await?;
    if let Err(e) =
        store_pending_archive_for_account(account_id, target_key_str, &new_archive_key).await
    {
        report_nonfatal(
            "chat.record",
            "Failed to store pending archive key, will retry on next attempt",
            e,
        );
    }
    Ok((Some(new_archive_key), true))
}

pub async fn clear_pending_archive_if_complete(
    account_id: &str,
    target_key_str: &str,
) {
    if let Err(e) = delete_pending_archive_for_account(account_id, target_key_str).await {
        report_nonfatal(
            "chat.record",
            "Failed to clear pending archive after successful write",
            e,
        );
    }
}