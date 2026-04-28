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

        @MainActor
        func presentShareSheet() -> Bool {
            guard let presenter = Self.topViewController() else {
                return false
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
            return true
        }

        if Thread.isMainThread {
            return MainActor.assumeIsolated { presentShareSheet() ? "true" : "false" }
        }

        let semaphore = DispatchSemaphore(value: 0)
        let started = SendableStringBox()
        DispatchQueue.main.async { @MainActor in
            started.value = presentShareSheet() ? "true" : "false"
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
        if Thread.isMainThread {
            UIPasteboard.general.string = text
            return "true"
        }

        let semaphore = DispatchSemaphore(value: 0)
        let copied = SendableStringBox()
        DispatchQueue.main.async {
            UIPasteboard.general.string = text
            copied.value = "true"
            semaphore.signal()
        }
        _ = semaphore.wait(timeout: .now() + 2.0)
        return copied.value
#elseif os(macOS)
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        return pasteboard.setString(text, forType: .string) ? "true" : "false"
#else
        let _ = text
        return "false"
#endif
    }

    /// Shares a file via the native share sheet.
    ///
    /// Input is JSON: `{"filename":"name.ext","data":"<base64>"}`.
    /// Writes to a temp directory and presents the share sheet with the file URL.
    @objc(shareFile:)
    public func shareFile(_ input: String) -> String {
        guard let jsonData = input.data(using: .utf8),
              let json = try? JSONSerialization.jsonObject(with: jsonData) as? [String: String],
              let filename = json["filename"],
              let b64 = json["data"],
              let fileData = Data(base64Encoded: b64)
        else {
            return "false"
        }

        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("oo_exports", isDirectory: true)
        try? FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        let fileURL = tempDir.appendingPathComponent(filename)
        do {
            try fileData.write(to: fileURL)
        } catch {
            return "false"
        }

#if os(iOS)
        @MainActor
        func presentFileSheet() -> Bool {
            guard let presenter = Self.topViewController() else {
                return false
            }

            let sheet = UIActivityViewController(activityItems: [fileURL], applicationActivities: nil)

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
            return true
        }

        if Thread.isMainThread {
            return MainActor.assumeIsolated { presentFileSheet() ? "true" : "false" }
        }

        let semaphore = DispatchSemaphore(value: 0)
        let started = SendableStringBox()
        DispatchQueue.main.async { @MainActor in
            started.value = presentFileSheet() ? "true" : "false"
            semaphore.signal()
        }
        _ = semaphore.wait(timeout: .now() + 2.0)
        return started.value
#elseif os(macOS)
        let services = NSSharingService.sharingServices(forItems: [fileURL])
        guard let service = services.first else {
            return "false"
        }
        service.perform(withItems: [fileURL])
        return "true"
#else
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
