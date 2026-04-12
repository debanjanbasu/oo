//! Sync operation handler registry.
//!
//! Replaces the monolithic `execute_operation` match arm with a dynamic
//! dispatch table. Core handlers register at startup; plugins register
//! via [`register_handler`] at init time.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{OnceLock, RwLock},
};

use anyhow::{Context, Result, anyhow};

use crate::{
    user::identity_context::IdentityContext,
    models::pending_operation::{OpType, PendingOperation},
};

/// What context a handler needs resolved before dispatch.
#[derive(Clone, Copy)]
pub enum CtxRequirement {
    /// No context needed (e.g., `Directory`).
    None,
    /// Needs `IdentityContext` resolved from `op.username`.
    Identity,
}

/// Resolved execution context passed to handler functions.
pub struct OpExecCtx {
    identity: Option<IdentityContext>,
}

impl OpExecCtx {
    /// Returns the resolved `IdentityContext`, or an error if not available.
    pub fn identity(&self) -> Result<&IdentityContext> {
        self.identity
            .as_ref()
            .context("IdentityContext required for this handler")
    }
}

type HandlerFuture<'a> = Pin<Box<dyn Future<Output = Result<()>> + 'a>>;

/// Handler function signature — takes an operation and execution context.
pub type HandlerFn = for<'a> fn(&'a PendingOperation, &'a OpExecCtx) -> HandlerFuture<'a>;

/// A registered handler for a sync operation type.
pub struct HandlerEntry {
    pub ctx: CtxRequirement,
    pub run: HandlerFn,
}

static REGISTRY: OnceLock<RwLock<HashMap<OpType, HandlerEntry>>> = OnceLock::new();

fn registry() -> &'static RwLock<HashMap<OpType, HandlerEntry>> {
    REGISTRY.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Register a handler for an `OpType`. Called during app init.
pub fn register_handler(op_type: OpType, entry: HandlerEntry) -> Result<()> {
    let mut map = registry()
        .write()
        .map_err(|_| anyhow!("handler registry poisoned"))?;
    if map.contains_key(&op_type) {
        return Err(anyhow!("handler already registered for {op_type:?}"));
    }
    map.insert(op_type, entry);
    drop(map);
    Ok(())
}

/// Execute a pending operation by looking up its handler.
pub async fn dispatch(op: &PendingOperation) -> Result<()> {
    let (ctx_req, run) = {
        let map = registry()
            .read()
            .map_err(|_| anyhow!("handler registry poisoned"))?;
        let entry = map
            .get(&op.op_type)
            .with_context(|| format!("no handler registered for {:?}", op.op_type))?;
        let pair = (entry.ctx, entry.run);
        drop(map);
        pair
    };

    let exec_ctx = match ctx_req {
        CtxRequirement::None => OpExecCtx { identity: None },
        CtxRequirement::Identity => OpExecCtx {
            identity: Some(IdentityContext::for_user(&op.username).await?),
        },
    };

    run(op, &exec_ctx).await
}
