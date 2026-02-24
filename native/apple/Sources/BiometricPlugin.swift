import LocalAuthentication
import Foundation
import Dispatch

/// Thread-safe mutable box for use across sendability boundaries.
private final class SendableBox<T: Sendable>: @unchecked Sendable {
    var value: T
    init(_ value: T) { self.value = value }
}

@objc(BiometricPlugin)
public class BiometricPlugin: NSObject {

    override init() {
        super.init()
    }

    /// Returns "true" if any biometric (Face ID / Touch ID / Optic ID) is enrolled.
    @objc public func canCheck() -> String {
        let context = LAContext()
        var error: NSError?
        let available = context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error)
        return available ? "true" : "false"
    }

    /// Prompts for biometric authentication. Blocks until the user responds.
    /// Returns "true" on success, "false" on failure/cancel.
    @objc public func authenticate(_ reason: String) -> String {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
            return "false"
        }

        let semaphore = DispatchSemaphore(value: 0)
        let result = SendableBox(false)

        context.evaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, localizedReason: reason) { success, _ in
            result.value = success
            semaphore.signal()
        }

        semaphore.wait()
        return result.value ? "true" : "false"
    }
}
