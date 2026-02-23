#[derive(Debug, Clone, Copy, Default)]
pub struct MockBiometricService;

impl MockBiometricService {
    #[must_use]
    pub const fn can_check() -> bool {
        false
    }
}
