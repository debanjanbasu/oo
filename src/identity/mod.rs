//! Identity record sync: context, record CRUD, watcher, models, child registry.

pub mod context;
pub mod models;

// Re-export from user domain (moved in migration)
pub use crate::user::record;
pub use crate::user::watcher;
