//! Background error reporting for detached async tasks.
//!
//! Unlike component-local futures, detached tasks are not caught by
//! `ErrorBoundary`. This module provides a minimal, user-visible error surface
//! while retaining detailed logs for diagnostics.

use std::{future::Future, sync::atomic::{AtomicU64, Ordering::Relaxed}};

use anyhow::Result;
use dioxus::{logger::tracing::warn, prelude::*};

use crate::helpers::{async_utils::now_epoch_millis, spawn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorSeverity {
    /// No user impact, log/debug only — not stored in `BACKGROUND_ERRORS`.
    Silent,
    /// User should know, no action required.
    Notice,
    /// User intervention helpful/needed.
    ActionRequired,
    /// User at risk of data loss or blocked workflow.
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundError {
    pub id: u64,
    pub domain: &'static str,
    pub message: String,
    pub epoch_ms: u64,
    pub severity: ErrorSeverity,
    pub op_id: Option<u64>,
    pub op_type: Option<&'static str>,
    pub target_key: Option<String>,
}

pub static BACKGROUND_ERRORS: GlobalSignal<Vec<BackgroundError>> = Signal::global(Vec::new);

static NEXT_BACKGROUND_ERROR_ID: AtomicU64 = AtomicU64::new(1);

use crate::config;

fn new_background_error(
    domain: &'static str,
    severity: ErrorSeverity,
    message: String,
    epoch_ms: u64,
) -> BackgroundError {
    BackgroundError {
        id: NEXT_BACKGROUND_ERROR_ID.fetch_add(1, Relaxed),
        domain,
        message,
        epoch_ms,
        severity,
        op_id: None,
        op_type: None,
        target_key: None,
    }
}

fn push_with_severity(domain: &'static str, severity: ErrorSeverity, message: impl Into<String>) {
    BACKGROUND_ERRORS.with_mut(|errors| {
        errors.push(new_background_error(
            domain,
            severity,
            message.into(),
            now_epoch_millis(),
        ));
        if errors.len() > config::storage::MAX_BACKGROUND_ERRORS {
            let to_remove = errors.len() - config::storage::MAX_BACKGROUND_ERRORS;
            errors.drain(..to_remove);
        }
    });
}

pub fn push_background_error(domain: &'static str, message: impl Into<String>) {
    push_with_severity(domain, ErrorSeverity::Notice, message);
}

pub fn report_nonfatal(domain: &'static str, context: &'static str, error: impl std::fmt::Display) {
    warn!("{context}: {error}");
    push_with_severity(domain, ErrorSeverity::Notice, format!("{context}: {error}"));
}

/// Concise macro for non-fatal error reporting. Replaces the 3-line
/// `if let Err(e) = expr { report_nonfatal(...); }` pattern.
///
/// Usage:
/// ```ignore
/// nonfatal!("domain", "context message", some_fallible_expr);
/// ```
#[macro_export]
macro_rules! nonfatal {
    ($domain:expr, $msg:expr, $expr:expr) => {
        if let Err(e) = $expr {
            $crate::storage::background_errors::report_nonfatal($domain, $msg, e);
        }
    };
}

pub fn report_nonfatal_with_severity(
    domain: &'static str,
    severity: ErrorSeverity,
    context: &'static str,
    error: impl std::fmt::Display,
) {
    if matches!(severity, ErrorSeverity::Silent) {
        return;
    }
    warn!("{context}: {error}");
    push_with_severity(domain, severity, format!("{context}: {error}"));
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
