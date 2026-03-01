//! Veilid integration layer: core lifecycle, table store, DHT store, and sync.

pub mod compression;
pub mod dht_store;
pub mod dht_sync;
pub mod dht_watcher;
pub mod pending_ops;
pub mod sync_manager;
pub mod sync_queue;
pub mod sync_task;
pub mod table_store;
pub mod task_orchestrator;
pub mod veilid_core;
