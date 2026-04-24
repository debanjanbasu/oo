//! Veilid integration layer: core lifecycle, table store, DHT store, and sync.

pub mod change_dispatcher;
mod coalesced_queue;
pub mod config;
pub mod core;
pub mod dict_sync;
pub mod startup;
pub mod store;
pub mod sync_manager;
pub mod table_store;
