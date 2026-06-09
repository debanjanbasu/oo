use std::collections::HashMap;

use anyhow::Error;
use autosurgeon::Hydrate;
use bytes::Bytes;
use veilid_core::{KeyPair, RecordKey, SharedSecret};

use crate::{
    chat::{
        manifest::{ConvSubkey, ConversationKeyRing, ConversationManifest, ConversationRoster},
        record,
    },
    compression::codec::CompressionDomain,
    config,
    helpers::bounded_concurrency::map_bounded,
    storage::{automerge::from_automerge, background_errors::report_nonfatal},
    veilid::{store, sync_manager},
};

use super::{MemberRemoteUpdate, MemberSubkeyChange, OwnerUpdates};

type MemberLoadResult = (usize, Result<(Option<Bytes>, Option<Bytes>), Error>);

/// Decode an optional automerge payload, reporting failures as nonfatal.
fn decode_automerge<T: Hydrate>(
    raw: Option<Bytes>,
    label: &'static str,
    context: &str,
) -> Option<T> {
    raw.and_then(|raw| {
        from_automerge::<T>(&raw)
            .inspect_err(|e| {
                report_nonfatal("chat.watcher", label, format!("{context}: {e}"));
            })
            .ok()
    })
}

pub(super) async fn load_owner_updates(
    manifest_key: &RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    manifest_changed: bool,
    roster_changed: bool,
    key_ring_changed: bool,
) -> OwnerUpdates {
    let loaded = match sync_manager::with_record(manifest_key, None::<&KeyPair>, |key| {
        let secret = secret.clone();
        async move {
            let (manifest, roster, key_ring) = tokio::try_join!(
                async {
                    if manifest_changed {
                        store::load_opt(
                            &key,
                            ConversationManifest::SUBKEY,
                            &secret,
                            true,
                            CompressionDomain::Structured,
                        )
                        .await
                    } else {
                        Ok(None)
                    }
                },
                async {
                    if roster_changed {
                        store::load_opt(
                            &key,
                            ConversationRoster::SUBKEY,
                            &secret,
                            true,
                            CompressionDomain::Structured,
                        )
                        .await
                    } else {
                        Ok(None)
                    }
                },
                async {
                    if key_ring_changed {
                        store::load_unencrypted(&key, ConversationKeyRing::SUBKEY, true).await
                    } else {
                        Ok(None)
                    }
                },
            )?;
            Ok((manifest, roster, key_ring))
        }
    })
    .await
    {
        Ok(loaded) => loaded,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load owner subkeys from DHT",
                format!("{manifest_key_str}: {e}"),
            );
            return OwnerUpdates::default();
        }
    };

    OwnerUpdates {
        manifest: decode_automerge(loaded.0, "Failed to decode remote manifest", manifest_key_str),
        roster: decode_automerge(loaded.1, "Failed to decode remote roster", manifest_key_str),
        key_ring: decode_automerge(loaded.2, "Failed to decode remote key ring", manifest_key_str),
    }
}

pub(super) async fn load_member_updates(
    manifest_key: &RecordKey,
    manifest_key_str: &str,
    secret: &SharedSecret,
    member_changes: &HashMap<usize, MemberSubkeyChange>,
) -> Vec<MemberRemoteUpdate> {
    if member_changes.is_empty() {
        return Vec::new();
    }

    let mut ordered_changes: Vec<_> = member_changes
        .iter()
        .map(|(member_index, change)| (*member_index, *change))
        .collect();
    ordered_changes.sort_unstable_by_key(|(member_index, _)| *member_index);

    let (results, dropped) = match sync_manager::with_record(manifest_key, None::<&KeyPair>, |key| {
        let ordered_changes = ordered_changes.clone();
        let secret = secret.clone();
        async move {
            Ok::<_, Error>(
                map_bounded(
                    ordered_changes,
                    config::chat::MAX_HYDRATE_CONCURRENCY,
                    move |(member_index, change)| {
                        let key = key.clone();
                        let secret = secret.clone();
                        async move {
                            let feed_meta = if change.feed_meta_changed {
                                store::load_opt(
                                    &key,
                                    record::member_feed_subkey(member_index),
                                    &secret,
                                    true,
                                    CompressionDomain::Structured,
                                )
                                .await
                            } else {
                                Ok(None)
                            };
                            let page_raw = if change.feed_meta_changed || change.page_changed {
                                store::load_opt(
                                    &key,
                                    record::member_page_subkey(member_index),
                                    &secret,
                                    true,
                                    CompressionDomain::Structured,
                                )
                                .await
                            } else {
                                Ok(None)
                            };
                            (
                                member_index,
                                feed_meta.and_then(|feed_meta| {
                                    page_raw.map(|page_raw| (feed_meta, page_raw))
                                }),
                            )
                        }
                    },
                )
                .await,
            )
        }
    })
    .await
    {
        Ok(results) => results,
        Err(e) => {
            report_nonfatal(
                "chat.watcher",
                "Failed to load member subkeys from DHT",
                format!("{manifest_key_str}: {e}"),
            );
            return Vec::new();
        }
    };
    if dropped > 0 {
        report_nonfatal(
            "chat.watcher",
            "Member subkey load task dropped before completion",
            format!("{manifest_key_str}: dropped={dropped}"),
        );
    }

    let mut updates = collect_member_updates(results, manifest_key_str);
    updates.sort_unstable_by_key(|update| update.member_index);
    updates
}

fn collect_member_updates(
    results: Vec<MemberLoadResult>,
    manifest_key_str: &str,
) -> Vec<MemberRemoteUpdate> {
    let mut updates = Vec::with_capacity(results.len());
    for (member_index, result) in results {
        match result {
            Ok((feed_meta_raw, page_raw)) => {
                let ctx = format!("{manifest_key_str}:{member_index}");
                updates.push(MemberRemoteUpdate {
                    member_index,
                    feed_meta: decode_automerge(
                        feed_meta_raw,
                        "Failed to decode remote feed meta",
                        &ctx,
                    ),
                    page_raw,
                });
            }
            Err(e) => report_nonfatal(
                "chat.watcher",
                "Failed to load member subkeys from DHT",
                format!("{manifest_key_str}:{member_index}: {e}"),
            ),
        }
    }
    updates
}
