//! Shared sync infrastructure: drain loop, pending operations, network-change notify.

pub mod handler;
pub mod init;
pub mod mutate;
pub mod orchestrator;
pub mod pending_ops;
pub mod queue;
pub mod queue_policy;
pub mod system_ops;
