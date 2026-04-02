//! Veilid integration layer: core lifecycle, table store, DHT store, and sync.

pub mod compression;
pub mod change_dispatcher;
pub mod config;
#[allow(clippy::redundant_pub_crate)]
pub(crate) mod dict_sync;
pub mod dict_trainer;
pub mod dht_context;
pub mod dht_store;
pub mod dht_sync;
pub mod dht_watcher;
pub mod pattern_extractor;
pub mod pending_ops;
pub mod recompression_manager;
pub mod sample_collector;
pub mod startup;
pub mod sync_manager;
pub mod sync_queue;
pub mod table_store;
pub mod task_orchestrator;
pub mod training_queue;
pub mod veilid_core;
