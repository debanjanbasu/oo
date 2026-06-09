//! Sync operation handler registry.
//!
//! Replaces the monolithic `execute_operation` match arm with a dynamic
//! dispatch table. Handlers register at startup via [`init_registry`].

use std::{collections::HashMap, future::Future, pin::Pin, sync::OnceLock};

use anyhow::{Context, Result, anyhow};

use crate::{
    models::pending_operation::{OpType, PendingOperation},
    user::identity_context::IdentityContext,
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

static REGISTRY: OnceLock<HashMap<OpType, HandlerEntry>> = OnceLock::new();

/// Seal the handler registry. Must be called exactly once at startup,
/// before any calls to [`dispatch`].
pub fn init_registry(map: HashMap<OpType, HandlerEntry>) -> Result<()> {
    REGISTRY
        .set(map)
        .map_err(|_| anyhow!("handler registry already initialized"))
}

/// Execute a pending operation by looking up its handler.
///
/// When `lane_identity` is `Some`, the pre-resolved context is reused for
/// handlers that require `CtxRequirement::Identity`, avoiding redundant
/// table-store lookups and KDF derivations within the same lane.
pub async fn dispatch(
    op: &PendingOperation,
    lane_identity: Option<&IdentityContext>,
) -> Result<()> {
    let map = REGISTRY.get().context("handler registry not initialized")?;
    let entry = map
        .get(&op.op_type)
        .with_context(|| format!("no handler registered for {:?}", op.op_type))?;
    let (ctx_req, run) = (entry.ctx, entry.run);

    let exec_ctx = match ctx_req {
        CtxRequirement::None => OpExecCtx { identity: None },
        CtxRequirement::Identity => {
            let identity = match lane_identity {
                Some(ctx) => ctx.clone(),
                None => IdentityContext::for_user(&op.username).await?,
            };
            OpExecCtx {
                identity: Some(identity),
            }
        }
    };

    run(op, &exec_ctx).await
}
