//! Direct peer-to-peer signaling via Veilid `app_message`.
//!
//! Ephemeral signals (typing, read hints, data nudges) are sent directly
//! to the peer's private route for instant delivery. DHT remains the
//! durable fallback — signals are fire-and-forget accelerators.

#[path = "signal_dispatch.rs"]
mod dispatch;
#[path = "signal_routes.rs"]
mod routes;

pub use super::signal_wire::PeerSignal;
pub use dispatch::handle_app_message;
pub use routes::{
    clear_route_cache, publish_local_route, release_local_route, send_signal,
};
