//! System-level sync operation handlers extracted from `sync/init.rs`.

use std::str;

use anyhow::{Context, Result};

use crate::{
    helpers::sync::store_trait::DhtSubkey,
    identity::{
        context::IdentityContext,
        models::SyncAppState,
        record as identity_record,
    },
    models::{app_state::AppState, pending_operation::PendingOperation},
    veilid::core::parse_record_key,
};

pub async fn sync_app_state(ctx: &IdentityContext) -> Result<()> {
    let state = crate::helpers::sync::store_trait::load_local::<AppState>(ctx.key_bytes()).await?;
    let sync = SyncAppState {
        nav_order: state.nav_order,
        theme: state.theme,
        ..SyncAppState::default()
    };
    sync.write_to(ctx.key.clone(), Some(ctx.keypair.clone()), &ctx.secret).await
}

pub async fn sync_app_state_op(_op: &PendingOperation, ctx: &IdentityContext) -> Result<()> {
    sync_app_state(ctx).await
}

pub async fn sync_directory(op: &PendingOperation) -> Result<()> {
    let identity_key = parse_record_key(
        str::from_utf8(&op.payload).context("Invalid directory payload")?,
    )?;
    identity_record::create_directory_entry(&op.username, &identity_key).await
}
