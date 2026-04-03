//! Veilid integration layer: core lifecycle, table store, DHT store, and sync.

pub mod change_dispatcher;
pub mod config;
#[allow(clippy::redundant_pub_crate)]
pub(crate) mod dict_sync;
pub mod store;
pub mod startup;
pub mod sync_manager;
pub mod table_store;
#[allow(clippy::redundant_pub_crate)]
pub mod core;
