import Foundation
import AVFoundation

/// A simple thread-safe box to store results from concurrent closures.
private final class SendableBox: @unchecked Sendable {
    var value: String = ""
}

@objc(QRScannerPlugin)
public class QRScannerPlugin: NSObject {

    /// Returns "true" if the device has a camera that supports video.
    @objc(canScan)
    public func canScan() -> String {
        let device = AVCaptureDevice.default(for: .video)
        return device != nil ? "true" : "false"
    }

    /// Prompts the user to scan a QR code via the camera.
    /// Blocks the calling thread until a QR code is detected or the user cancels.
    /// Returns the decoded string, or empty string on failure/cancel.
    @objc(scan)
    public func scan() -> String {
        let semaphore = DispatchSemaphore(value: 0)
        let result = SendableBox()

        DispatchQueue.main.async {
            let scanner = QRCaptureController { code in
                result.value = code
                semaphore.signal()
            } onCancel: {
                semaphore.signal()
            }
            scanner.present()
        }

        _ = semaphore.wait(timeout: .now() + 120.0)
        return result.value
    }
}

// MARK: - AVFoundation QR capture

private class QRCaptureController: NSObject, AVCaptureMetadataOutputObjectsDelegate {
    private var session: AVCaptureSession?
    private let onResult: (String) -> Void
    private let onCancel: () -> Void
    private var didCapture = false

    init(onResult: @escaping (String) -> Void, onCancel: @escaping () -> Void) {
        self.onResult = onResult
        self.onCancel = onCancel
        super.init()
    }

    func present() {
        let status = AVCaptureDevice.authorizationStatus(for: .video)
        switch status {
        case .authorized:
            startCapture()
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .video) { granted in
                DispatchQueue.main.async {
                    if granted { self.startCapture() } else { self.onCancel() }
                }
            }
        default:
            onCancel()
        }
    }

    private func startCapture() {
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device) else {
            onCancel()
            return
        }

        let session = AVCaptureSession()
        session.addInput(input)

        let output = AVCaptureMetadataOutput()
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]

        self.session = session
        session.startRunning()
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard !didCapture,
              let obj = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
              let value = obj.stringValue, !value.isEmpty else {
            return
        }
        didCapture = true
        session?.stopRunning()
        session = nil
        onResult(value)
    }
}
