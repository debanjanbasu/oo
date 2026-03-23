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
                let _ = req.state.persist(&req.username).await;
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
        let (migrated, _) = MIGRATION_REGISTRY.migrate_to_current("AppState", &bytes)?;
        let payload = &migrated[4..];
        let (stored_labels, last_active_route) =
            unpack::<app_state_capnp::AppState, _>(payload, |root| {
                let items = root.nav_bar_items().get();
                let labels: Vec<String> = (0..items.len())
                    .filter_map(|i| items.at(i).label().get().as_str().ok().map(str::to_string))
                    .collect();
                let last_active_route = root
                    .last_active_route()
                    .get()
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                Ok((labels, last_active_route))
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
        Ok(Self {
            nav_bar_items: reconciled,
            last_active_route,
        })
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
        let _ = crate::veilid::sample_collector::collect_structured(
            crate::veilid::pattern_extractor::extract_structured_pattern(
                &["nav_order", "last_active_route"]
            )
        );
        Ok(())
    }

/// Enqueues this state for serialized background persistence.
    pub fn enqueue_persist(&self, username: String) {
        let _ = persist_queue().send(PersistRequest {
            username,
            state: self.clone(),
        });
    }

    fn to_capnp(&self) -> Result<Vec<u8>> {
        let payload = pack::<app_state_capnp::AppState>(|mut root| {
            let len = u32::try_from(self.nav_bar_items.len()).unwrap_or(u32::MAX);
            let mut items_builder = root.nav_bar_items().init(len);
            for (i, item) in self.nav_bar_items.iter().enumerate() {
                let idx = u32::try_from(i).unwrap_or(u32::MAX);
                let mut entry = items_builder.at(idx).get();
                entry.icon().set_str(item.icon);
                entry.label().set_str(item.label);
                entry.route().set_str(item.route);
            }
            root.last_active_route().set_str(&self.last_active_route);
        })?;
        let mut result = 1u32.to_le_bytes().to_vec();
        result.extend(payload);
        Ok(result)
    }
}
