//! Persisted UI state (nav bar order and last active route) serialised to
//! Veilid's table store via Cap'n Proto.

use crate::{
    helpers::{
        capnp::{pack, unpack},
        migration::{enqueue_stale_rewrite, migrate_and_unpack},
        spawn,
    },
    models::generated::app_state_capnp,
    router::nav_item::{NavItemData, NavItemId},
    compression::{
        patterns::extract_structured_pattern,
        samples::collect_structured,
    },
    veilid::table_store,
};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};
use std::{collections::HashSet, str::FromStr, sync::Arc};
use tokio::sync::mpsc;

const APP_STATE_TABLE: &str = "oo_app_state";
const APP_STATE_COLS: u32 = 1;
const COL_STATE: u32 = 0;
/// Current schema version for the `AppState` Cap'n Proto struct.
const APP_STATE_SCHEMA_VERSION: u32 = 2;
/// Type name for migration registry lookups.
const APP_STATE_TYPE_NAME: &str = "AppState";

struct PersistRequest {
    username: Arc<str>,
    state: AppState,
}

/// Initialises the background persist queue. Must be called once from the
/// `App` component's `use_hook` so the receiver lives on the Dioxus runtime
/// and is automatically recreated on hot-reload.
pub fn init_persist_queue() {
    let (tx, mut rx) = mpsc::unbounded_channel::<PersistRequest>();
    spawn(async move {
        while let Some(req) = rx.recv().await {
            if let Err(e) = req.state.persist(&req.username).await {
                warn!(
                    "Failed to persist enqueued AppState for {}: {e}",
                    req.username
                );
            }
        }
    });
    *PERSIST_TX.write() = Some(tx);
}

/// Global sender half — set by [`init_persist_queue`].
static PERSIST_TX: GlobalSignal<Option<mpsc::UnboundedSender<PersistRequest>>> =
    Signal::global(|| None);

/// Application-level UI state persisted per user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppState {
    /// User-reordered navigation bar items.
    pub nav_bar_items: Vec<NavItemData>,
    /// Route the user was last viewing, restored on next session.
    pub last_active_route: String,
    /// UI theme preference (`"system"`, `"light"`, `"dark"`, etc.).
    pub theme: String,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            nav_bar_items: Vec::new(),
            last_active_route: String::new(),
            theme: "system".to_owned(),
        }
    }
}

impl AppState {
    /// Loads only the theme preference from persisted state.
    ///
    /// Used during early boot (before PIN gate) to apply the correct theme
    /// without the overhead of full nav reconciliation.
    pub async fn load_theme(username: &str) -> String {
        let Ok(Some(bytes)) = table_store::load_opt(
            APP_STATE_TABLE, APP_STATE_COLS, COL_STATE, username.as_bytes(),
        ).await else {
            return "system".to_owned();
        };
        migrate_and_unpack(APP_STATE_TYPE_NAME, APP_STATE_SCHEMA_VERSION, bytes, |b| {
            unpack::<app_state_capnp::AppState, _>(b, |root| {
                let theme = match root.theme().get().as_str() {
                    Ok(s) if !s.is_empty() => s.to_owned(),
                    _ => "system".to_owned(),
                };
                Ok((theme, root.schema_version()))
            })
        })
        .map_or_else(|_| "system".to_owned(), |(theme, _)| theme)
    }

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
                theme: "system".to_owned(),
            });
        };

        let ((stored_labels, last_active_route, theme), version) =
            migrate_and_unpack(APP_STATE_TYPE_NAME, APP_STATE_SCHEMA_VERSION, bytes, |b| {
                unpack::<app_state_capnp::AppState, _>(b, |root| {
                let labels = root.nav_bar_labels().get();
                let labels: Vec<String> = (0..labels.len())
                    .filter_map(|i| labels.at(i).get().as_str().ok().map(str::to_string))
                    .collect();
                let last_active_route = match root
                    .last_active_route()
                    .get()
                    .as_str()
                {
                    Ok(s) => s.to_owned(),
                    Err(e) => {
                        warn!("Corrupted last_active_route in stored data: {e}");
                        String::new()
                    }
                };
                let theme = match root.theme().get().as_str() {
                    Ok(s) if !s.is_empty() => s.to_owned(),
                    _ => "system".to_owned(),
                };
                Ok(((labels, last_active_route, theme), root.schema_version()))
                })
            })?;
        // Reconcile: keep saved order, de-duplicate, then append any new canonical items.
        let mut seen = HashSet::new();
        let mut reconciled: Vec<NavItemData> = stored_labels
            .iter()
            .filter_map(|label| NavItemId::from_str(label).ok())
            .filter_map(|id| canonical_items.iter().find(|c| c.id == id).copied())
            .filter(|item| seen.insert(item.id))
            .collect();
        for &canonical in canonical_items {
            if !seen.contains(&canonical.id) {
                reconciled.push(canonical);
            }
        }
        let state = Self {
            nav_bar_items: reconciled,
            last_active_route,
            theme,
        };

        // Stale but non-breaking: re-pack in background to drop deprecated field bytes.
        if version < APP_STATE_SCHEMA_VERSION {
            let cleaned = state.to_capnp()?;
            enqueue_stale_rewrite(
                APP_STATE_TABLE,
                APP_STATE_COLS,
                COL_STATE,
                username.as_bytes().to_vec(),
                cleaned,
                APP_STATE_TYPE_NAME,
            );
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
        let _ = collect_structured(
            extract_structured_pattern(
                &["nav_order", "last_active_route"],
            ),
        );
        Ok(())
    }

    /// Enqueues this state for serialized background persistence.
    pub fn enqueue_persist(&self, username: &str) {
        if let Some(tx) = PERSIST_TX.read().as_ref()
            && let Err(e) = tx.send(PersistRequest {
                username: Arc::from(username),
                state: self.clone(),
            })
        {
            warn!("Failed to enqueue AppState persist request: {e}");
        }
    }

    fn to_capnp(&self) -> Result<Vec<u8>> {
        pack::<app_state_capnp::AppState>(|mut root| {
            root.schema_version().set(APP_STATE_SCHEMA_VERSION);
            #[allow(clippy::cast_possible_truncation)]
            let len = self.nav_bar_items.len() as u32;
            let mut labels_builder = root.nav_bar_labels().init(len);
            for (i, item) in self.nav_bar_items.iter().enumerate() {
                #[allow(clippy::cast_possible_truncation)]
                let idx = i as u32;
                labels_builder.at(idx).set_str(item.label);
            }
            root.last_active_route().set_str(&self.last_active_route);
            root.theme().set_str(&self.theme);
        })
    }
}
