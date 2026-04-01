//! Persisted UI state (nav bar order and last active route) serialised to
//! Veilid's table store via Cap'n Proto.

use crate::{
    helpers::{capnp::{pack, unpack}, migration::MIGRATION_REGISTRY, spawn},
    models::generated::app_state_capnp,
    router::nav_item::NavItemData,
    veilid::table_store,
};

use anyhow::Result;
use std::{
    collections::HashSet,
    sync::OnceLock,
};
use tokio::sync::mpsc;

const APP_STATE_TABLE: &str = "oo_app_state";
const APP_STATE_COLS: u32 = 1;
const COL_STATE: u32 = 0;
/// Current schema version for the `AppState` Cap'n Proto struct.
const APP_STATE_SCHEMA_VERSION: u32 = 1;
/// Type name for migration registry lookups.
const APP_STATE_TYPE_NAME: &str = "AppState";

struct PersistRequest {
    username: String,
    state: AppState,
}

static PERSIST_QUEUE: OnceLock<mpsc::UnboundedSender<PersistRequest>> = OnceLock::new();

fn persist_queue() -> &'static mpsc::UnboundedSender<PersistRequest> {
    PERSIST_QUEUE.get_or_init(|| {
        let (tx, mut rx) = mpsc::unbounded_channel::<PersistRequest>();
        spawn(async move {
            while let Some(req) = rx.recv().await {
                if let Err(e) = req.state.persist(&req.username).await {
                    dioxus::logger::tracing::warn!(
                        "Failed to persist enqueued AppState for {}: {e}",
                        req.username
                    );
                }
            }
        });
        tx
    })
}

/// Application-level UI state persisted per user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppState {
    /// User-reordered navigation bar items.
    pub nav_bar_items: Vec<NavItemData>,
    /// Route the user was last viewing, restored on next session.
    pub last_active_route: String,
}

impl AppState {
    /// Loads persisted state and reconciles it with the canonical nav items.
    ///
    /// Reconciliation preserves the user's saved order while ensuring any newly
    /// added canonical items are appended (and duplicates are removed).
    ///
    /// On stale data (`version < APP_STATE_SCHEMA_VERSION`):
    /// - Breaking migrations run synchronously before returning.
    /// - Non-breaking staleness spawns a background re-write to clean deprecated bytes.
    pub async fn hydrate(username: &str, canonical_items: &[NavItemData]) -> Result<Self> {
        let bytes = table_store::load_opt(
            APP_STATE_TABLE,
            APP_STATE_COLS,
            COL_STATE,
            username.as_bytes(),
        )
        .await?;
        let Some(bytes) = bytes else {
            return Ok(Self {
                nav_bar_items: canonical_items.to_vec(),
                last_active_route: String::new(),
            });
        };

        // Apply breaking migrations (if any registered) before deserialization.
        let data_bytes = MIGRATION_REGISTRY.maybe_migrate(
            APP_STATE_TYPE_NAME,
            APP_STATE_SCHEMA_VERSION,
            bytes,
            |b| unpack::<app_state_capnp::AppState, _>(b, |root| Ok(root.schema_version())),
        )?;

        let (stored_labels, last_active_route, version) =
            unpack::<app_state_capnp::AppState, _>(&data_bytes, |root| {
                let labels = root.nav_bar_labels().get();
                let labels: Vec<String> = (0..labels.len())
                    .filter_map(|i| labels.at(i).get().as_str().ok().map(str::to_string))
                    .collect();
                let last_active_route = root
                    .last_active_route()
                    .get()
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                Ok((labels, last_active_route, root.schema_version()))
            })?;
        // Reconcile: keep saved order, de-duplicate, then append any new canonical items.
        let mut seen = HashSet::new();
        let mut reconciled: Vec<NavItemData> = stored_labels
            .iter()
            .filter_map(|label| {
                canonical_items.iter().find(|c| c.label == label.as_str()).copied()
            })
            .filter(|item| seen.insert(item.label))
            .collect();
        for &canonical in canonical_items {
            if !seen.contains(canonical.label) {
                reconciled.push(canonical);
            }
        }
        let state = Self {
            nav_bar_items: reconciled,
            last_active_route,
        };

        // Stale but non-breaking: re-pack in background to drop deprecated field bytes.
        if version < APP_STATE_SCHEMA_VERSION {
            let cleaned = state.to_capnp()?;
            let name = username.to_string();
            spawn(async move {
                if let Err(e) = table_store::store(
                    APP_STATE_TABLE,
                    APP_STATE_COLS,
                    COL_STATE,
                    name.as_bytes(),
                    &cleaned,
                )
                .await
                {
                    dioxus::logger::tracing::warn!(
                        "Failed to rewrite stale AppState payload for {}: {e}",
                        name
                    );
                }
            });
        }

        Ok(state)
    }

    /// Serializes and writes the current state to the Veilid table store.
    pub async fn persist(&self, username: &str) -> Result<()> {
        let buf = self.to_capnp()?;
        table_store::store(
            APP_STATE_TABLE,
            APP_STATE_COLS,
            COL_STATE,
            username.as_bytes(),
            &buf,
        )
        .await?;
        if let Err(e) = crate::veilid::sample_collector::collect_structured(
            crate::veilid::pattern_extractor::extract_structured_pattern(
                &["nav_order", "last_active_route"],
            ),
        ) {
            dioxus::logger::tracing::warn!(
                "Failed to collect AppState structured sample for compression training: {:?}",
                e
            );
        }
        Ok(())
    }

    /// Enqueues this state for serialized background persistence.
    pub fn enqueue_persist(&self, username: String) {
        if let Err(e) = persist_queue().send(PersistRequest {
            username,
            state: self.clone(),
        }) {
            dioxus::logger::tracing::warn!(
                "Failed to enqueue AppState persist request: {:?}",
                e
            );
        }
    }

    fn to_capnp(&self) -> Result<Vec<u8>> {
        pack::<app_state_capnp::AppState>(|mut root| {
            root.schema_version().set(APP_STATE_SCHEMA_VERSION);
            let len = u32::try_from(self.nav_bar_items.len()).unwrap_or(u32::MAX);
            let mut labels_builder = root.nav_bar_labels().init(len);
            for (i, item) in self.nav_bar_items.iter().enumerate() {
                let idx = u32::try_from(i).unwrap_or(u32::MAX);
                labels_builder.at(idx).set_str(item.label);
            }
            root.last_active_route().set_str(&self.last_active_route);
        })
    }
}
