//! DHT `ValueChange` watcher for real-time pull synchronization.

mod chat_watcher;
mod identity_watcher;

pub use chat_watcher::handle_feed_change;
pub use identity_watcher::handle_dht_change;
