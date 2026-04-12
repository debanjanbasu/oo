//! Persisted UI state (nav bar order, last active route, theme) serialised
//! locally via dual-format `CrdtModel` (Cap'n Proto + automerge).

use crate::{
    helpers::capnp::{pack, unpack},
    storage::{snapshots::RetentionPolicy, store_trait::CrdtModel},
    user::sync_models::FeatureId,
    models::{generated::app_state_capnp, pending_operation::OpType},
    router::nav_item::{NavItemData, NavItemId},
    user::ctx::UserCtx,
};

use anyhow::Result;
use autosurgeon::{Hydrate, Reconcile};
use std::{collections::HashSet, str::FromStr};

/// Current schema version for the `AppState` Cap'n Proto struct.
const APP_STATE_SCHEMA_VERSION: u32 = 2;

/// Application-level UI state persisted per user.
///
/// Fields are CRDT-friendly primitives. Nav items are stored as string IDs
/// and reconciled with canonical `NavItemData` at the call site.
#[derive(Clone, Debug, Default, PartialEq, Eq, Reconcile, Hydrate)]
pub struct AppState {
    pub nav_order: Vec<String>,
    pub last_active_route: String,
    pub theme: String,
    pub retention_policy: RetentionPolicy,
}

impl AppState {
    /// Save locally and enqueue for background DHT sync.
    pub async fn persist_and_sync(self, ctx: &UserCtx) -> Result<()> {
        <Self as CrdtModel>::persist_and_sync(&self, ctx).await
    }

    /// Reconcile stored nav order with canonical items.
    ///
    /// Preserves the user's saved order while ensuring newly added canonical
    /// items are appended and duplicates are removed.
    #[must_use]
    pub fn reconcile_nav(&self, canonical_items: &[NavItemData]) -> Vec<NavItemData> {
        let mut seen = HashSet::new();
        let mut reconciled: Vec<NavItemData> = self
            .nav_order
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
        reconciled
    }
}

const fn retention_to_u8(p: RetentionPolicy) -> u8 {
    match p {
        RetentionPolicy::Days30 => 0,
        RetentionPolicy::Days90 => 1,
        RetentionPolicy::Forever => 2,
    }
}

const fn u8_to_retention(v: u8) -> RetentionPolicy {
    match v {
        1 => RetentionPolicy::Days90,
        2 => RetentionPolicy::Forever,
        _ => RetentionPolicy::Days30,
    }
}

fn pack_app_state(state: &AppState) -> Result<Vec<u8>> {
    pack::<app_state_capnp::AppState>(|mut root| {
        root.schema_version().set(APP_STATE_SCHEMA_VERSION);
        // SAFETY: Cap'n Proto lists are limited to u32::MAX elements; nav_order has a handful of items.
        #[allow(clippy::cast_possible_truncation)]
        let len = state.nav_order.len() as u32;
        let mut labels_builder = root.nav_bar_labels().init(len);
        for (i, label) in state.nav_order.iter().enumerate() {
            // SAFETY: Loop index bounded by nav_order.len() which fits in u32 (see len above).
            #[allow(clippy::cast_possible_truncation)]
            let idx = i as u32;
            labels_builder.at(idx).set_str(label);
        }
        root.last_active_route().set_str(&state.last_active_route);
        root.theme().set_str(&state.theme);
        root.retention_policy().set(retention_to_u8(state.retention_policy));
    })
}

fn unpack_app_state(bytes: &[u8]) -> Result<(AppState, u32)> {
    unpack::<app_state_capnp::AppState, _>(bytes, |root| {
        let labels = root.nav_bar_labels().get();
        let nav_order: Vec<String> = (0..labels.len())
            .filter_map(|i| labels.at(i).get().as_str().ok().map(str::to_string))
            .collect();
        let last_active_route = root
            .last_active_route()
            .get()
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let theme = match root.theme().get().as_str() {
            Ok(s) if !s.is_empty() => s.to_owned(),
            _ => "system".to_owned(),
        };
        Ok((
            AppState {
                nav_order,
                last_active_route,
                theme,
                retention_policy: u8_to_retention(root.retention_policy()),
            },
            root.schema_version(),
        ))
    })
}

impl CrdtModel for AppState {
    const ID: &'static str = "app_state";
    const DISPLAY_NAME: &'static str = "AppState";
    const OP_TYPE: OpType = OpType::AppState;
    const SCHEMA_VERSION: u32 = APP_STATE_SCHEMA_VERSION;

    fn feature_id() -> FeatureId {
        FeatureId::new("app_state")
    }

    fn pack(&self) -> Result<Vec<u8>> {
        pack_app_state(self)
    }

    fn unpack(bytes: &[u8]) -> Result<(Self, u32)> {
        unpack_app_state(bytes)
    }
}
