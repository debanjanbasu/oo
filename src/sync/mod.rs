//! Shared sync infrastructure: drain loop, pending operations, network-change notify.

pub mod handler;
pub mod init;
pub mod model;
pub mod mutate;
pub mod orchestrator;
pub mod pending_ops;
pub mod queue;
pub mod storage;
