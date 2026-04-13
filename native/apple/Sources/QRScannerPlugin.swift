import AVFoundation
import Foundation
import Vision

#if os(macOS)
import AppKit
#endif
#if os(iOS)
import UIKit
#endif

/// Thread-safe box for passing a result across isolation boundaries.
private final class ResultBox: @unchecked Sendable {
    var value: String = ""
}

@objc(QRScannerPlugin)
public final class QRScannerPlugin: NSObject {
    private static let lock = NSLock()
    private static nonisolated(unsafe) var activeScanner: QRCaptureController?

    private static func setActiveScanner(_ scanner: QRCaptureController?) {
        lock.lock()
        activeScanner = scanner
        lock.unlock()
    }

    /// Returns "true" if the device has a camera that supports video.
    /// Also returns true when permission is not yet determined, since we
    /// request access at scan time.
    @objc(canScan)
    public func canScan() -> String {
        let status = AVCaptureDevice.authorizationStatus(for: .video)
        if status == .notDetermined {
            return "true"
        }
        return AVCaptureDevice.default(for: .video) != nil ? "true" : "false"
    }

    /// Synchronous QR scan callable from any thread.
    /// Dispatches to the main thread for camera UI and blocks until complete.
    @objc(scanSync)
    public func scanSync() -> String {
        let resultBox = ResultBox()
        let semaphore = DispatchSemaphore(value: 0)
        DispatchQueue.main.async {
            let scanner = QRCaptureController { code in
                Self.setActiveScanner(nil)
                resultBox.value = code
                semaphore.signal()
            } onCancel: {
                Self.setActiveScanner(nil)
                semaphore.signal()
            }
            Self.setActiveScanner(scanner)
            Task { @MainActor in
                await scanner.present()
            }
        }
        semaphore.wait()
        return resultBox.value
    }

    @objc(scanImageWithCompletionHandler:)
    public func scanImage() async -> String {
#if os(macOS)
        return await withCheckedContinuation { continuation in
            Task { @MainActor in
                let panel = NSOpenPanel()
                panel.canChooseFiles = true
                panel.canChooseDirectories = false
                panel.allowsMultipleSelection = false
                panel.allowedContentTypes = [.image]
                
                if panel.runModal() == .OK,
                   let url = panel.url,
                   let image = NSImage(contentsOf: url),
                   let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
                    let code = Self.decodeQRCode(from: cgImage)
                    continuation.resume(returning: code)
                } else {
                    continuation.resume(returning: "")
                }
            }
        }
#else
        return ""
#endif
    }

    private static func decodeQRCode(from cgImage: CGImage) -> String {
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
        do {
            try handler.perform([request])
            return request.results?.first?.payloadStringValue ?? ""
        } catch {
            return ""
        }
    }
}

// MARK: - Modernized QR Capture Controller

@MainActor
private final class QRCaptureController: NSObject, @preconcurrency AVCaptureVideoDataOutputSampleBufferDelegate {
    private var session: AVCaptureSession?
    private let onResult: (String) -> Void
    private let onCancel: () -> Void
    
    private let scanQueue = DispatchQueue(label: "com.oo.qrscanner.vision", qos: .userInitiated)
    private let requestHandler = VNSequenceRequestHandler()
    private let barcodeRequest: VNDetectBarcodesRequest = {
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        return request
    }()
    
    private var isFinished = false

#if os(macOS)
    private weak var previewHostView: NSView?
    private var previewOverlayView: NSView?
#endif
#if os(iOS)
    private weak var previewHostView: UIView?
    private var previewOverlayView: UIView?
#endif
    private var previewLayer: AVCaptureVideoPreviewLayer?

    init(onResult: @escaping (String) -> Void, onCancel: @escaping () -> Void) {
        self.onResult = onResult
        self.onCancel = onCancel
        super.init()
    }

    func present() async {
        let status = AVCaptureDevice.authorizationStatus(for: .video)
        switch status {
        case .authorized:
            await startCapture()
        case .notDetermined:
            let granted = await AVCaptureDevice.requestAccess(for: .video)
            if granted {
                await startCapture()
            } else {
                finish(with: nil)
            }
        default:
            finish(with: nil)
        }
    }

    private func finish(with value: String?) {
        guard !isFinished else { return }
        isFinished = true
        
        let localSession = session
        session = nil
        
        nonisolated(unsafe) let localSessionCopy = localSession
        DispatchQueue.global(qos: .userInitiated).async {
            localSessionCopy?.stopRunning()
        }
        
        hidePreview()
        
        if let value = value, !value.isEmpty {
            onResult(value)
        } else {
            onCancel()
        }
    }

    private func startCapture() async {
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device) else {
            finish(with: nil)
            return
        }

        let session = AVCaptureSession()
        session.beginConfiguration()

#if os(iOS)
        if session.canSetSessionPreset(.inputPriority) {
            session.sessionPreset = .inputPriority
        }
#endif

        guard session.canAddInput(input) else {
            session.commitConfiguration()
            finish(with: nil)
            return
        }
        session.addInput(input)

        // Select highest resolution format
        if let format = device.formats.max(by: { f1, f2 in
            let d1 = CMVideoFormatDescriptionGetDimensions(f1.formatDescription)
            let d2 = CMVideoFormatDescriptionGetDimensions(f2.formatDescription)
            let p1 = d1.width * d1.height
            let p2 = d2.width * d2.height
            if p1 != p2 { return p1 < p2 }
            let fr1 = f1.videoSupportedFrameRateRanges.map(\.maxFrameRate).max() ?? 0
            let fr2 = f2.videoSupportedFrameRateRanges.map(\.maxFrameRate).max() ?? 0
            return fr1 < fr2
        }) {
            do {
                try device.lockForConfiguration()
                device.activeFormat = format
                if let maxRange = format.videoSupportedFrameRateRanges.max(by: { $0.maxFrameRate < $1.maxFrameRate }) {
                    device.activeVideoMinFrameDuration = maxRange.minFrameDuration
                    device.activeVideoMaxFrameDuration = maxRange.minFrameDuration
                }
                device.unlockForConfiguration()
                NSLog("[QRScanner] Highest resolution set: \(CMVideoFormatDescriptionGetDimensions(format.formatDescription).width)x\(CMVideoFormatDescriptionGetDimensions(format.formatDescription).height)")
            } catch {
                NSLog("[QRScanner] Config failed: \(error)")
            }
        }

        let output = AVCaptureVideoDataOutput()
        output.alwaysDiscardsLateVideoFrames = true
        output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
        
        guard session.canAddOutput(output) else {
            session.commitConfiguration()
            finish(with: nil)
            return
        }
        session.addOutput(output)
        output.setSampleBufferDelegate(self, queue: scanQueue)
        
        session.commitConfiguration()
        self.session = session
        
        showPreview(session: session)
        
        nonisolated(unsafe) let captureSession = session
        DispatchQueue.global(qos: .userInitiated).async {
            captureSession.startRunning()
        }
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer, from connection: AVCaptureConnection) {
        guard !isFinished, let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
        
        do {
            try requestHandler.perform([barcodeRequest], on: pixelBuffer)
            if let result = barcodeRequest.results?.first?.payloadStringValue, !result.isEmpty {
                Task { @MainActor in
                    self.finish(with: result)
                }
            }
        } catch {}
    }

    private func showPreview(session: AVCaptureSession) {
#if os(macOS)
        guard let hostView = (NSApp.keyWindow ?? NSApp.mainWindow)?.contentView else { return }
#else
        let activeScene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        guard let hostView = activeScene?.windows.first(where: \.isKeyWindow)?.rootViewController?.view else { return }
#endif

        let overlay: PlatformView = {
#if os(macOS)
            let v = NSView(frame: hostView.bounds)
            v.autoresizingMask = [.width, .height]
            v.wantsLayer = true
            v.layer?.backgroundColor = NSColor.black.cgColor
            return v
#else
            let v = UIView(frame: hostView.bounds)
            v.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            v.backgroundColor = .black
            return v
#endif
        }()

        let previewLayer = AVCaptureVideoPreviewLayer(session: session)
        previewLayer.frame = overlay.bounds
        previewLayer.videoGravity = .resizeAspectFill
#if os(macOS)
        overlay.layer?.addSublayer(previewLayer)
#else
        overlay.layer.addSublayer(previewLayer)
#endif

        setupUI(on: overlay)
        hostView.addSubview(overlay)
        
        self.previewHostView = hostView
        self.previewOverlayView = overlay
        self.previewLayer = previewLayer
    }

    private func setupUI(on overlay: PlatformView) {
#if os(macOS)
        let closeButton = NSButton(title: "Cancel", target: self, action: #selector(cancelFromPreview))
        closeButton.bezelStyle = .rounded
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(closeButton)

        let hint = NSTextField(labelWithString: "Point your camera at the QR code")
        hint.textColor = .white
        hint.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(hint)
#else
        let closeButton = UIButton(type: .system)
        closeButton.setTitle("Cancel", for: .normal)
        closeButton.tintColor = .white
        closeButton.backgroundColor = UIColor.black.withAlphaComponent(0.5)
        closeButton.layer.cornerRadius = 10
        closeButton.addTarget(self, action: #selector(cancelFromPreview), for: .touchUpInside)
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(closeButton)

        let hint = UILabel()
        hint.text = "Point your camera at the QR code"
        hint.textColor = .white
        hint.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(hint)
#endif

        NSLayoutConstraint.activate([
            closeButton.topAnchor.constraint(equalTo: safeAreaTop(for: overlay), constant: 16),
            closeButton.trailingAnchor.constraint(equalTo: safeAreaTrailing(for: overlay), constant: -16),
            hint.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
            hint.bottomAnchor.constraint(equalTo: safeAreaBottom(for: overlay), constant: -24)
        ])
    }

    private func hidePreview() {
        previewLayer?.removeFromSuperlayer()
        previewOverlayView?.removeFromSuperview()
        previewOverlayView = nil
        previewHostView = nil
        previewLayer = nil
    }

    @objc private func cancelFromPreview() {
        finish(with: nil)
    }
    
    // Helpers
    private func safeAreaTop(for view: PlatformView) -> NSLayoutYAxisAnchor {
#if os(macOS)
        return view.topAnchor
#else
        return view.safeAreaLayoutGuide.topAnchor
#endif
    }
    private func safeAreaBottom(for view: PlatformView) -> NSLayoutYAxisAnchor {
#if os(macOS)
        return view.bottomAnchor
#else
        return view.safeAreaLayoutGuide.bottomAnchor
#endif
    }
    private func safeAreaTrailing(for view: PlatformView) -> NSLayoutXAxisAnchor {
#if os(macOS)
        return view.trailingAnchor
#else
        return view.safeAreaLayoutGuide.trailingAnchor
#endif
    }
}

#if os(macOS)
typealias PlatformView = NSView
#else
typealias PlatformView = UIView
#endif
