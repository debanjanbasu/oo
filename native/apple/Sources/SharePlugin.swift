import Foundation

#if os(iOS)
import UIKit
#elseif os(macOS)
import AppKit
#endif

private final class SendableStringBox: @unchecked Sendable {
    var value = "false"
}

@objc(SharePlugin)
public final class SharePlugin: NSObject {
    /// Shares text, optionally with an embedded image.
    ///
    /// If the input starts with `{"text":`, it is parsed as JSON with
    /// `text` and optional `image` (base64) fields. Otherwise the
    /// entire string is shared as plain text.
    @objc(shareText:)
    public func shareText(_ input: String) -> String {
#if os(iOS)
        var items: [Any] = []

        if input.hasPrefix("{\"text\":"),
           let data = input.data(using: .utf8),
           let json = try? JSONSerialization.jsonObject(with: data) as? [String: String]
        {
            items.append(json["text"] ?? input)
            if let b64 = json["image"],
               let imgData = Data(base64Encoded: b64),
               let image = UIImage(data: imgData)
            {
                items.append(image)
            }
        } else {
            items.append(input)
        }

        let semaphore = DispatchSemaphore(value: 0)
        let started = SendableStringBox()

        DispatchQueue.main.async { @MainActor in
            guard let presenter = Self.topViewController() else {
                started.value = "false"
                semaphore.signal()
                return
            }

            let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)

            if let popover = sheet.popoverPresentationController {
                popover.sourceView = presenter.view
                popover.sourceRect = CGRect(
                    x: presenter.view.bounds.midX,
                    y: presenter.view.bounds.midY,
                    width: 1,
                    height: 1
                )
                popover.permittedArrowDirections = []
            }

            presenter.present(sheet, animated: true)
            started.value = "true"
            semaphore.signal()
        }

        _ = semaphore.wait(timeout: .now() + 2.0)
        return started.value
#else
        var items: [Any] = []

        if input.hasPrefix("{\"text\":"),
           let data = input.data(using: .utf8),
           let json = try? JSONSerialization.jsonObject(with: data) as? [String: String]
        {
            items.append(json["text"] ?? input)
            if let b64 = json["image"],
               let imgData = Data(base64Encoded: b64),
               let image = NSImage(data: imgData)
            {
                items.append(image)
            }
        } else {
            items.append(input)
        }

        let services = NSSharingService.sharingServices(forItems: items)
        guard let service = services.first else {
            return "false"
        }
        service.perform(withItems: items)
        return "true"
#endif
    }

    @objc(copyText:)
    public func copyText(_ text: String) -> String {
#if os(iOS)
        DispatchQueue.main.async {
            UIPasteboard.general.string = text
        }
        return "true"
#elseif os(macOS)
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        return pasteboard.setString(text, forType: .string) ? "true" : "false"
#else
        let _ = text
        return "false"
#endif
    }

#if os(iOS)
    @MainActor
    private static func topViewController() -> UIViewController? {
        let activeScene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first

        var controller = activeScene?.windows.first(where: \.isKeyWindow)?.rootViewController
            ?? activeScene?.windows.first?.rootViewController

        while let presented = controller?.presentedViewController {
            controller = presented
        }
        return controller
    }
#endif
}
