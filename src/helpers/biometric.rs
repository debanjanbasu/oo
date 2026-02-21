#[derive(Debug, Clone, Copy, Default)]
pub struct MockBiometricService;

impl MockBiometricService {
    #[must_use]
    pub const fn can_check(&self) -> bool {
        false
    }
}

#[must_use]
pub const fn get_biometric_service() -> MockBiometricService {
    MockBiometricService
}
