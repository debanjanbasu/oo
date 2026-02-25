import Foundation

/// Stores the pending deep link URL received by the app via URL scheme.
/// Thread-safe via serial queue.
@objc(DeepLinkPlugin)
public class DeepLinkPlugin: NSObject {

    private static let queue = DispatchQueue(label: "com.oo.deeplink")
    private static var _pendingUrl: String = ""

    /// Called by the app delegate when a URL opens the app.
    @objc public class func setPendingUrl(_ url: String) {
        queue.sync { _pendingUrl = url }
    }

    /// Returns the pending URL (or empty string if none), then clears it.
    @objc(pendingUrl)
    public func pendingUrl() -> String {
        DeepLinkPlugin.queue.sync {
            let url = DeepLinkPlugin._pendingUrl
            DeepLinkPlugin._pendingUrl = ""
            return url
        }
    }
}
