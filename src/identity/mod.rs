//! Backward-compatibility re-exports — identity code now lives in `user/`.

pub use crate::user::identity_context as context;
pub use crate::user::sync_models as models;

// Re-export from user domain (moved in migration)
pub use crate::user::record;
pub use crate::user::watcher;
