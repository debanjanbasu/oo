//! Veilid API lifecycle: singleton init, update processing, watches, invite handlers.

mod api;
mod app_message;
pub(crate) mod invite;
mod updates;
pub(crate) mod watches;

pub use api::{get_veilid_api, veilid_shutdown};
pub use watches::{
    cancel_all_watches, is_watched_conversation, unwatch_conversation, watch_conversation,
    watch_feed,
};
