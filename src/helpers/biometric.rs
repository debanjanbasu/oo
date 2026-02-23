//! Stub biometric authentication service (no-op until native integrations land).

/// Placeholder for a platform biometric API (Face ID, Touch ID, etc.).
#[derive(Debug, Clone, Copy, Default)]
pub struct MockBiometricService;

impl MockBiometricService {
    /// Returns whether the current platform supports biometric checks.
    #[must_use]
    pub const fn can_check() -> bool {
        false
    }
}
