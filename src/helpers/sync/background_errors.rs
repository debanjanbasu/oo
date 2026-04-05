//! Background error reporting for detached async tasks.
//!
//! Unlike component-local futures, detached tasks are not caught by
//! `ErrorBoundary`. This module provides a minimal, user-visible error surface
//! while retaining detailed logs for diagnostics.

use std::future::Future;

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};

use crate::helpers::{async_utils::now_epoch_millis, spawn};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundError {
    pub domain: &'static str,
    pub message: String,
    pub epoch_ms: u64,
}

pub static BACKGROUND_ERRORS: GlobalSignal<Vec<BackgroundError>> =
    Signal::global(Vec::new);

const MAX_BACKGROUND_ERRORS: usize = 20;

pub fn push_background_error(domain: &'static str, message: impl Into<String>) {
    BACKGROUND_ERRORS.with_mut(|errors| {
        errors.push(BackgroundError {
            domain,
            message: message.into(),
            epoch_ms: now_epoch_millis(),
        });
        if errors.len() > MAX_BACKGROUND_ERRORS {
            let to_remove = errors.len() - MAX_BACKGROUND_ERRORS;
            errors.drain(..to_remove);
        }
    });
}

pub fn report_nonfatal(domain: &'static str, context: &'static str, error: impl std::fmt::Display) {
    warn!("{context}: {error}");
    push_background_error(domain, format!("{context}: {error}"));
}

pub fn spawn_report(
    domain: &'static str,
    context: &'static str,
    task: impl Future<Output = Result<()>> + 'static,
) {
    spawn(async move {
        if let Err(e) = task.await {
            report_nonfatal(domain, context, e);
        }
    });
}

pub fn dismiss_background_error(index: usize) {
    BACKGROUND_ERRORS.with_mut(|errors| {
        if index < errors.len() {
            errors.remove(index);
        }
    });
}

pub fn clear_background_errors() {
    BACKGROUND_ERRORS.with_mut(Vec::clear);
}
