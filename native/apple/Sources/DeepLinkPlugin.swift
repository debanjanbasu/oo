import Foundation

/// Stores the pending deep link URL received by the app via URL scheme.
/// Thread-safe via serial queue.
@objc(DeepLinkPlugin)
public class DeepLinkPlugin: NSObject {

    private static let lock = NSLock()
    private static nonisolated(unsafe) var pendingUrlValue: String = ""

    /// Called by the app delegate when a URL opens the app.
    @objc public class func setPendingUrl(_ url: String) {
        lock.lock()
        pendingUrlValue = url
        lock.unlock()
    }

    /// Returns the pending URL (or empty string if none), then clears it.
    @objc(pendingUrl)
    public func pendingUrl() -> String {
        DeepLinkPlugin.lock.lock()
        let url = DeepLinkPlugin.pendingUrlValue
        DeepLinkPlugin.pendingUrlValue = ""
        DeepLinkPlugin.lock.unlock()
        return url
    }
}
