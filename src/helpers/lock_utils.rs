use std::sync::PoisonError;
use tokio::sync::Mutex;

pub fn with_lock_recovery<T, F: FnOnce() -> T>(result: std::sync::LockResult<T>, context: &str) -> T {
    result.unwrap_or_else(|e| {
        dioxus::logger::tracing::warn!("{context} lock poisoned, recovering: {e}");
        e.into_inner()
    })
}

pub async fn with_async_lock_recovery<T>(result: tokio::sync::MutexGuard<'static, T>, context: &str) -> tokio::sync::MutexGuard<'static, T> {
    match result {
        Ok(guard) => guard,
        Err(e) => {
            dioxus::logger::tracing::warn!("{context} async lock poisoned, recovering: {e}");
            e.into_inner()
        }
    }
}