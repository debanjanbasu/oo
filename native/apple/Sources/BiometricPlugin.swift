import Foundation
import LocalAuthentication

/// A simple thread-safe box to store results from concurrent closures.
private final class SendableBox: @unchecked Sendable {
    var value: Bool = false
}

@objc(BiometricPlugin)
public class BiometricPlugin: NSObject {
    
    /// Returns "true" if biometrics or passcode are available.
    @objc(canCheck)
    public func canCheck() -> String {
        let context = LAContext()
        var error: NSError?
        return context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) ? "true" : "false"
    }

    /// Prompts for authentication. 
    /// This function blocks the caller, so it MUST be called from a background thread in Rust.
    /// `LAContext.evaluatePolicy` is thread-safe — the system handles UI presentation internally.
    @objc(authenticate:)
    public func authenticate(_ reason: String) -> String {
        let semaphore = DispatchSemaphore(value: 0)
        let result = SendableBox()
        
        let context = LAContext()
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, _ in
            result.value = success
            semaphore.signal()
        }
        
        semaphore.wait()
        return result.value ? "true" : "false"
    }
}
