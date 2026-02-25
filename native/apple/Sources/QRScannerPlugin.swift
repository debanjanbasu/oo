import AVFoundation
import Foundation
import Metal
import MetalFX
import MetalKit
import Vision
#if os(macOS)
import AppKit
import UniformTypeIdentifiers
#endif
#if os(iOS)
import UIKit
#endif

/// A simple thread-safe box to store results from concurrent closures.
private final class SendableBox: @unchecked Sendable {
    var value: String = ""
}

@objc(QRScannerPlugin)
public class QRScannerPlugin: NSObject {
    private static let lock = NSLock()
    private static nonisolated(unsafe) var activeScanner: QRCaptureController?

    private static func setActiveScanner(_ scanner: QRCaptureController?) {
        lock.lock()
        activeScanner = scanner
        lock.unlock()
    }

    private static func clearActiveScanner() -> QRCaptureController? {
        lock.lock()
        let scanner = activeScanner
        activeScanner = nil
        lock.unlock()
        return scanner
    }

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
                QRScannerPlugin.setActiveScanner(nil)
                semaphore.signal()
            } onCancel: {
                QRScannerPlugin.setActiveScanner(nil)
                semaphore.signal()
            }
            QRScannerPlugin.setActiveScanner(scanner)
            scanner.present()
        }

        let waitResult = semaphore.wait(timeout: .now() + 120.0)
        if waitResult == .timedOut {
            DispatchQueue.main.async {
                QRScannerPlugin.clearActiveScanner()?.cancel()
            }
        }
        return result.value
    }

    @objc(scanImage)
    public func scanImage() -> String {
#if os(macOS)
        let semaphore = DispatchSemaphore(value: 0)
        let result = SendableBox()
        DispatchQueue.main.async {
            let panel = NSOpenPanel()
            panel.canChooseFiles = true
            panel.canChooseDirectories = false
            panel.allowsMultipleSelection = false
            panel.allowedContentTypes = [.image]
            guard panel.runModal() == .OK,
                  let url = panel.url,
                  let image = NSImage(contentsOf: url),
                  let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
                semaphore.signal()
                return
            }
            result.value = Self.decodeQRCode(from: cgImage)
            semaphore.signal()
        }
        _ = semaphore.wait(timeout: .now() + 120.0)
        return result.value
#else
        return ""
#endif
    }

    private static func decodeQRCode(from cgImage: CGImage) -> String {
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
        guard (try? handler.perform([request])) != nil else {
            return ""
        }
        let observations = request.results ?? []
        for observation in observations {
            if let value = observation.payloadStringValue, !value.isEmpty {
                return value
            }
        }
        return ""
    }
}

// MARK: - MetalFX camera renderer

private final class MetalFXCameraRenderer: NSObject, MTKViewDelegate {
    private struct PipelineConfig: Equatable {
        let inputWidth: Int
        let inputHeight: Int
        let outputWidth: Int
        let outputHeight: Int
    }

    private let stateLock = NSLock()
    private weak var view: MTKView?
    private let device: MTLDevice
    private let commandQueue: MTLCommandQueue
    private let textureCache: CVMetalTextureCache
    private let targetFrameRate: Double

    private var latestPixelBuffer: CVPixelBuffer?
    private var latestMotionPixelBuffer: CVPixelBuffer?
    private var pipelineConfig: PipelineConfig?
    private var temporalScaler: (any MTLFXTemporalScaler)?
    private var frameInterpolator: (any MTLFXFrameInterpolator)?
    private var scaledTextures: [MTLTexture] = []
    private var interpolatedInputTexture: MTLTexture?
    private var previousInputTexture: MTLTexture?
    private var depthTexture: MTLTexture?
    private var zeroMotionTexture: MTLTexture?
    private var latestSampleTime = CMTime.invalid
    private var lastProcessedSampleTime = CMTime.invalid
    private var lastProcessedSampleSeconds: Double?
    private var hasScaledFrame = false
    private var currentScaledIndex = 0
    private var fpsSampleCount = 0
    private var fpsSampleStart = CFAbsoluteTimeGetCurrent()

    init?(view: MTKView, targetFrameRate: Double) {
        guard let device = view.device,
              let commandQueue = device.makeCommandQueue() else {
            return nil
        }
        var cache: CVMetalTextureCache?
        guard CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &cache) == kCVReturnSuccess,
              let textureCache = cache else {
            return nil
        }
        self.view = view
        self.device = device
        self.commandQueue = commandQueue
        self.textureCache = textureCache
        self.targetFrameRate = max(1.0, targetFrameRate)
        super.init()
    }

    func enqueue(pixelBuffer: CVPixelBuffer, sampleTime: CMTime, motionPixelBuffer: CVPixelBuffer?) {
        stateLock.lock()
        latestPixelBuffer = pixelBuffer
        latestMotionPixelBuffer = motionPixelBuffer
        latestSampleTime = sampleTime
        stateLock.unlock()
    }

    func stop() {
        stateLock.lock()
        latestPixelBuffer = nil
        latestMotionPixelBuffer = nil
        stateLock.unlock()
        pipelineConfig = nil
        temporalScaler = nil
        frameInterpolator = nil
        scaledTextures.removeAll(keepingCapacity: false)
        interpolatedInputTexture = nil
        previousInputTexture = nil
        depthTexture = nil
        zeroMotionTexture = nil
        latestSampleTime = .invalid
        lastProcessedSampleTime = .invalid
        lastProcessedSampleSeconds = nil
        hasScaledFrame = false
        currentScaledIndex = 0
        fpsSampleCount = 0
        fpsSampleStart = CFAbsoluteTimeGetCurrent()
    }

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        _ = size
    }

    func draw(in view: MTKView) {
        guard let drawable = view.currentDrawable else {
            return
        }

        stateLock.lock()
        let pixelBuffer = latestPixelBuffer
        let motionPixelBuffer = latestMotionPixelBuffer
        let sampleTime = latestSampleTime
        stateLock.unlock()

        guard let pixelBuffer else {
            return
        }

        let drawableWidth = max(1, drawable.texture.width)
        let drawableHeight = max(1, drawable.texture.height)
        let sampleChanged = sampleTime.isValid
            && (!lastProcessedSampleTime.isValid || CMTimeCompare(sampleTime, lastProcessedSampleTime) != 0)

        guard let commandBuffer = commandQueue.makeCommandBuffer() else {
            return
        }
        if sampleChanged,
           let sourceTexture = makeSourceTexture(from: pixelBuffer) {
            let inputWidth = CVPixelBufferGetWidth(pixelBuffer)
            let inputHeight = CVPixelBufferGetHeight(pixelBuffer)
            let (outputWidth, outputHeight) = aspectFitSize(
                inputWidth: inputWidth,
                inputHeight: inputHeight,
                maxWidth: drawableWidth,
                maxHeight: drawableHeight
            )
            guard inputWidth > 0,
                  inputHeight > 0,
                  ensurePipeline(
                      inputWidth: inputWidth,
                      inputHeight: inputHeight,
                      outputWidth: outputWidth,
                      outputHeight: outputHeight
                  ) else {
                return
            }
            guard scaledTextures.count == 2,
                  let temporalScaler else {
                return
            }

            let nextIndex = hasScaledFrame ? (currentScaledIndex + 1) % 2 : 0
            let motionTexture = makeMotionTexture(
                from: motionPixelBuffer,
                expectedWidth: inputWidth,
                expectedHeight: inputHeight
            ) ?? zeroMotionTexture
            var inputTextureForUpscale: MTLTexture = sourceTexture
            if hasScaledFrame,
               let frameInterpolator,
               let interpolatedInputTexture,
               let previousInputTexture,
               let depthTexture,
               let motionTexture {
                let sampleSeconds = CMTimeGetSeconds(sampleTime)
                let previousSeconds = lastProcessedSampleSeconds ?? sampleSeconds
                let delta = max(Float(sampleSeconds - previousSeconds), Float(1.0 / targetFrameRate))
                frameInterpolator.shouldResetHistory = false
                frameInterpolator.colorTexture = sourceTexture
                frameInterpolator.prevColorTexture = previousInputTexture
                frameInterpolator.depthTexture = depthTexture
                frameInterpolator.motionTexture = motionTexture
                frameInterpolator.motionVectorScaleX = 1.0
                frameInterpolator.motionVectorScaleY = 1.0
                frameInterpolator.deltaTime = delta
                frameInterpolator.nearPlane = 0.01
                frameInterpolator.farPlane = 1000.0
                frameInterpolator.fieldOfView = 60.0
                frameInterpolator.aspectRatio = Float(inputWidth) / Float(max(inputHeight, 1))
                frameInterpolator.jitterOffsetX = 0.0
                frameInterpolator.jitterOffsetY = 0.0
                frameInterpolator.outputTexture = interpolatedInputTexture
                frameInterpolator.encode(commandBuffer: commandBuffer)
                inputTextureForUpscale = interpolatedInputTexture
            } else {
                frameInterpolator?.shouldResetHistory = true
            }

            temporalScaler.reset = !hasScaledFrame
            temporalScaler.colorTexture = inputTextureForUpscale
            temporalScaler.depthTexture = depthTexture
            temporalScaler.motionTexture = motionTexture
            temporalScaler.inputContentWidth = inputWidth
            temporalScaler.inputContentHeight = inputHeight
            temporalScaler.motionVectorScaleX = 1.0
            temporalScaler.motionVectorScaleY = 1.0
            temporalScaler.jitterOffsetX = 0.0
            temporalScaler.jitterOffsetY = 0.0
            temporalScaler.outputTexture = scaledTextures[nextIndex]
            temporalScaler.encode(commandBuffer: commandBuffer)

            if let previousInputTexture,
               let blit = commandBuffer.makeBlitCommandEncoder() {
                blit.copy(
                    from: sourceTexture,
                    sourceSlice: 0,
                    sourceLevel: 0,
                    sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                    sourceSize: MTLSize(width: inputWidth, height: inputHeight, depth: 1),
                    to: previousInputTexture,
                    destinationSlice: 0,
                    destinationLevel: 0,
                    destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0)
                )
                blit.endEncoding()
            }

            currentScaledIndex = nextIndex
            hasScaledFrame = true
            lastProcessedSampleTime = sampleTime
            lastProcessedSampleSeconds = CMTimeGetSeconds(sampleTime)
        }

        guard hasScaledFrame,
              scaledTextures.indices.contains(currentScaledIndex) else {
            return
        }

        let finalTexture: MTLTexture
        finalTexture = scaledTextures[currentScaledIndex]

        let renderPass = MTLRenderPassDescriptor()
        renderPass.colorAttachments[0].texture = drawable.texture
        renderPass.colorAttachments[0].loadAction = .clear
        renderPass.colorAttachments[0].storeAction = .store
        renderPass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1)
        commandBuffer.makeRenderCommandEncoder(descriptor: renderPass)?.endEncoding()

        guard let blit = commandBuffer.makeBlitCommandEncoder() else {
            return
        }
        let destinationOrigin = MTLOrigin(
            x: max(0, (drawableWidth - finalTexture.width) / 2),
            y: max(0, (drawableHeight - finalTexture.height) / 2),
            z: 0
        )
        blit.copy(
            from: finalTexture,
            sourceSlice: 0,
            sourceLevel: 0,
            sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
            sourceSize: MTLSize(width: finalTexture.width, height: finalTexture.height, depth: 1),
            to: drawable.texture,
            destinationSlice: 0,
            destinationLevel: 0,
            destinationOrigin: destinationOrigin
        )
        blit.endEncoding()

        commandBuffer.present(drawable)
        commandBuffer.commit()
        fpsSampleCount += 1
        if fpsSampleCount >= 120 {
            let now = CFAbsoluteTimeGetCurrent()
            let elapsed = max(0.0001, now - fpsSampleStart)
            let fps = Double(fpsSampleCount) / elapsed
            NSLog("[QRScanner] preview fps: %.1f", fps)
            fpsSampleCount = 0
            fpsSampleStart = now
        }
    }

    private func ensurePipeline(
        inputWidth: Int,
        inputHeight: Int,
        outputWidth: Int,
        outputHeight: Int
    ) -> Bool {
        let requested = PipelineConfig(
            inputWidth: inputWidth,
            inputHeight: inputHeight,
            outputWidth: outputWidth,
            outputHeight: outputHeight
        )
        if pipelineConfig == requested,
           temporalScaler != nil,
           scaledTextures.count == 2,
           depthTexture != nil,
           zeroMotionTexture != nil {
            if frameInterpolator != nil,
               (interpolatedInputTexture == nil || previousInputTexture == nil) {
                return false
            }
            return true
        }
        NSLog(
            "[QRScanner] MetalFX pipeline input=%dx%d output=%dx%d",
            requested.inputWidth,
            requested.inputHeight,
            requested.outputWidth,
            requested.outputHeight
        )

        let temporalDescriptor = MTLFXTemporalScalerDescriptor()
        temporalDescriptor.colorTextureFormat = .bgra8Unorm
        temporalDescriptor.depthTextureFormat = .r32Float
        temporalDescriptor.motionTextureFormat = .rg16Float
        temporalDescriptor.outputTextureFormat = .bgra8Unorm
        temporalDescriptor.inputWidth = inputWidth
        temporalDescriptor.inputHeight = inputHeight
        temporalDescriptor.outputWidth = outputWidth
        temporalDescriptor.outputHeight = outputHeight
        temporalDescriptor.isAutoExposureEnabled = true
        temporalDescriptor.requiresSynchronousInitialization = true

        guard let temporalScaler = temporalDescriptor.makeTemporalScaler(device: device) else {
            NSLog("[QRScanner] MetalFX temporal scaler unavailable on this device")
            return false
        }

        var scaledUsage = temporalScaler.outputTextureUsage
        scaledUsage.insert(.shaderRead)
        guard let scaledA = makeTexture(
            width: outputWidth,
            height: outputHeight,
            pixelFormat: .bgra8Unorm,
            usage: scaledUsage,
            storageMode: .private
        ),
        let scaledB = makeTexture(
            width: outputWidth,
            height: outputHeight,
            pixelFormat: .bgra8Unorm,
            usage: scaledUsage,
            storageMode: .private
        ) else {
            return false
        }

        let frameDescriptor = MTLFXFrameInterpolatorDescriptor()
        frameDescriptor.colorTextureFormat = .bgra8Unorm
        frameDescriptor.outputTextureFormat = .bgra8Unorm
        frameDescriptor.depthTextureFormat = .r32Float
        frameDescriptor.motionTextureFormat = .rg16Float
        frameDescriptor.uiTextureFormat = .invalid
        frameDescriptor.inputWidth = inputWidth
        frameDescriptor.inputHeight = inputHeight
        frameDescriptor.outputWidth = inputWidth
        frameDescriptor.outputHeight = inputHeight

        let frameInterpolator = frameDescriptor.makeFrameInterpolator(device: device)
        var interpolatedInput: MTLTexture?
        var previousInput: MTLTexture?
        if let frameInterpolator {
            var interpolatedUsage = frameInterpolator.outputTextureUsage
            interpolatedUsage.insert(.shaderRead)
            guard let interpolated = makeTexture(
                width: inputWidth,
                height: inputHeight,
                pixelFormat: .bgra8Unorm,
                usage: interpolatedUsage,
                storageMode: .private
            ),
            let previous = makeTexture(
                width: inputWidth,
                height: inputHeight,
                pixelFormat: .bgra8Unorm,
                usage: [.shaderRead],
                storageMode: .private
            ) else {
                return false
            }
            interpolatedInput = interpolated
            previousInput = previous
        } else {
            NSLog("[QRScanner] MetalFX frame interpolation unavailable; using temporal upscale only")
        }

        var depthUsage = temporalScaler.depthTextureUsage
        if let frameInterpolator {
            depthUsage.formUnion(frameInterpolator.depthTextureUsage)
        }
        depthUsage.insert(.shaderRead)
        var motionUsage = temporalScaler.motionTextureUsage
        if let frameInterpolator {
            motionUsage.formUnion(frameInterpolator.motionTextureUsage)
        }
        motionUsage.insert(.shaderRead)

        guard let depth = makeTexture(
            width: inputWidth,
            height: inputHeight,
            pixelFormat: .r32Float,
            usage: depthUsage,
            storageMode: .shared
        ),
        let zeroMotion = makeTexture(
            width: inputWidth,
            height: inputHeight,
            pixelFormat: .rg16Float,
            usage: motionUsage,
            storageMode: .shared
        ) else {
            return false
        }

        zeroFillDepth(texture: depth)
        zeroFillMotion(texture: zeroMotion)

        self.pipelineConfig = requested
        self.temporalScaler = temporalScaler
        self.frameInterpolator = frameInterpolator
        self.scaledTextures = [scaledA, scaledB]
        self.interpolatedInputTexture = interpolatedInput
        self.previousInputTexture = previousInput
        self.depthTexture = depth
        self.zeroMotionTexture = zeroMotion
        self.hasScaledFrame = false
        self.currentScaledIndex = 0
        self.lastProcessedSampleSeconds = nil
        return true
    }

    private func aspectFitSize(
        inputWidth: Int,
        inputHeight: Int,
        maxWidth: Int,
        maxHeight: Int
    ) -> (Int, Int) {
        let safeInputWidth = max(1, inputWidth)
        let safeInputHeight = max(1, inputHeight)
        let safeMaxWidth = max(1, maxWidth)
        let safeMaxHeight = max(1, maxHeight)
        let inputAspect = Double(safeInputWidth) / Double(safeInputHeight)
        let maxAspect = Double(safeMaxWidth) / Double(safeMaxHeight)
        if maxAspect > inputAspect {
            let height = safeMaxHeight
            let width = max(1, Int((Double(height) * inputAspect).rounded(.down)))
            return (width, height)
        }
        let width = safeMaxWidth
        let height = max(1, Int((Double(width) / inputAspect).rounded(.down)))
        return (width, height)
    }

    private func makeTexture(
        width: Int,
        height: Int,
        pixelFormat: MTLPixelFormat,
        usage: MTLTextureUsage,
        storageMode: MTLStorageMode
    ) -> MTLTexture? {
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: pixelFormat,
            width: width,
            height: height,
            mipmapped: false
        )
        descriptor.usage = usage
        descriptor.storageMode = storageMode
        return device.makeTexture(descriptor: descriptor)
    }

    private func makeSourceTexture(from pixelBuffer: CVPixelBuffer) -> MTLTexture? {
        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)
        var cvTexture: CVMetalTexture?
        let status = CVMetalTextureCacheCreateTextureFromImage(
            kCFAllocatorDefault,
            textureCache,
            pixelBuffer,
            nil,
            .bgra8Unorm,
            width,
            height,
            0,
            &cvTexture
        )
        guard status == kCVReturnSuccess,
              let cvTexture,
              let texture = CVMetalTextureGetTexture(cvTexture) else {
            return nil
        }
        return texture
    }

    private func makeMotionTexture(
        from pixelBuffer: CVPixelBuffer?,
        expectedWidth: Int,
        expectedHeight: Int
    ) -> MTLTexture? {
        guard let pixelBuffer,
              CVPixelBufferGetWidth(pixelBuffer) == expectedWidth,
              CVPixelBufferGetHeight(pixelBuffer) == expectedHeight else {
            return nil
        }
        var cvTexture: CVMetalTexture?
        let status = CVMetalTextureCacheCreateTextureFromImage(
            kCFAllocatorDefault,
            textureCache,
            pixelBuffer,
            nil,
            .rg16Float,
            expectedWidth,
            expectedHeight,
            0,
            &cvTexture
        )
        guard status == kCVReturnSuccess,
              let cvTexture,
              let texture = CVMetalTextureGetTexture(cvTexture) else {
            return nil
        }
        return texture
    }

    private func zeroFillDepth(texture: MTLTexture) {
        let bytesPerRow = texture.width * MemoryLayout<Float>.stride
        let region = MTLRegionMake2D(0, 0, texture.width, texture.height)
        let zeros = [Float](repeating: 0, count: texture.width * texture.height)
        zeros.withUnsafeBytes { buffer in
            if let base = buffer.baseAddress {
                texture.replace(region: region, mipmapLevel: 0, withBytes: base, bytesPerRow: bytesPerRow)
            }
        }
    }

    private func zeroFillMotion(texture: MTLTexture) {
        let bytesPerRow = texture.width * 2 * MemoryLayout<UInt16>.stride
        let region = MTLRegionMake2D(0, 0, texture.width, texture.height)
        let zeros = [UInt16](repeating: 0, count: texture.width * texture.height * 2)
        zeros.withUnsafeBytes { buffer in
            if let base = buffer.baseAddress {
                texture.replace(region: region, mipmapLevel: 0, withBytes: base, bytesPerRow: bytesPerRow)
            }
        }
    }
}

// MARK: - AVFoundation + Vision QR capture

private final class QRCaptureController: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate, @unchecked Sendable {
    private var session: AVCaptureSession?
    private let onResult: (String) -> Void
    private let onCancel: () -> Void
    private let stateLock = NSLock()
    private let scanQueue = DispatchQueue(label: "com.oo.qrscanner.vision", qos: .userInitiated)
    private let requestHandler = VNSequenceRequestHandler()
    private let barcodeRequest: VNDetectBarcodesRequest = {
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        return request
    }()
    private let opticalFlowRequest: VNTrackOpticalFlowRequest = {
        let request = VNTrackOpticalFlowRequest()
        request.outputPixelFormat = kCVPixelFormatType_TwoComponent16Half
        request.computationAccuracy = .veryHigh
        return request
    }()
    private var didFinish = false
#if os(macOS)
    private weak var previewHostView: NSView?
    private var previewOverlayView: NSView?
#endif
#if os(iOS)
    private weak var previewHostView: UIView?
    private var previewOverlayView: UIView?
#endif
    private var previewView: MTKView?
    private var previewRenderer: MetalFXCameraRenderer?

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
                DispatchQueue.main.async { [weak self] in
                    guard let self else { return }
                    if granted { self.startCapture() } else { self.finish(with: nil) }
                }
            }
        default:
            finish(with: nil)
        }
    }

    func cancel() {
        finish(with: nil)
    }

    private func finish(with value: String?) {
        if !Thread.isMainThread {
            DispatchQueue.main.async { [weak self] in
                self?.finish(with: value)
            }
            return
        }
        stateLock.lock()
        if didFinish {
            stateLock.unlock()
            return
        }
        didFinish = true
        stateLock.unlock()
        session?.stopRunning()
#if os(macOS)
        hidePreviewOnMain()
#endif
#if os(iOS)
        hidePreviewOnMain()
#endif
        previewRenderer?.stop()
        previewRenderer = nil
        previewView = nil
        session = nil
        if let value, !value.isEmpty {
            onResult(value)
        } else {
            onCancel()
        }
    }

    private func isFinished() -> Bool {
        stateLock.lock()
        let finished = didFinish
        stateLock.unlock()
        return finished
    }

    private func startCapture() {
        guard let device = AVCaptureDevice.default(for: .video),
              let input = try? AVCaptureDeviceInput(device: device) else {
            finish(with: nil)
            return
        }

        let session = AVCaptureSession()
        session.beginConfiguration()
#if os(macOS)
        let presets: [AVCaptureSession.Preset] = [.photo, .hd4K3840x2160, .hd1920x1080, .high]
        for preset in presets where session.canSetSessionPreset(preset) {
            session.sessionPreset = preset
            break
        }
#else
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
        configureCaptureFormat(device)

        let output = AVCaptureVideoDataOutput()
        output.alwaysDiscardsLateVideoFrames = true
        output.videoSettings = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        ]
        guard session.canAddOutput(output) else {
            session.commitConfiguration()
            finish(with: nil)
            return
        }
        session.addOutput(output)
        output.setSampleBufferDelegate(self, queue: scanQueue)
        session.commitConfiguration()

        self.session = session
#if os(macOS) || os(iOS)
        showPreviewOnMain()
#endif
        session.startRunning()
    }

    private func configureCaptureFormat(_ device: AVCaptureDevice) {
        let best = device.formats.compactMap { format -> (AVCaptureDevice.Format, Int, Double)? in
            let dimensions = CMVideoFormatDescriptionGetDimensions(format.formatDescription)
            let maxFrameRate = format.videoSupportedFrameRateRanges
                .map(\.maxFrameRate)
                .max() ?? 0
            guard dimensions.width > 0, dimensions.height > 0, maxFrameRate > 0 else {
                return nil
            }
            let pixels = Int(dimensions.width) * Int(dimensions.height)
            return (format, pixels, maxFrameRate)
        }
        .max { lhs, rhs in
            if lhs.1 != rhs.1 {
                return lhs.1 < rhs.1
            }
            if lhs.2 != rhs.2 {
                return lhs.2 < rhs.2
            }
            return false
        }

        guard let (format, _, maxFrameRate) = best else {
            return
        }
        do {
            try device.lockForConfiguration()
            device.activeFormat = format
            let target = maxFrameRate
            let scale = CMTimeScale(max(1, Int32(target.rounded())))
            let duration = CMTime(value: 1, timescale: scale)
            device.activeVideoMinFrameDuration = duration
            device.activeVideoMaxFrameDuration = duration
            device.unlockForConfiguration()
            let dimensions = CMVideoFormatDescriptionGetDimensions(format.formatDescription)
            NSLog(
                "[QRScanner] camera format=%dx%d target_fps=%.1f max_fps=%.1f",
                dimensions.width,
                dimensions.height,
                target,
                maxFrameRate
            )
        } catch {
            // Keep default capture format if the device cannot be reconfigured.
        }
    }

    private func computeOpticalFlow(from pixelBuffer: CVPixelBuffer) -> CVPixelBuffer? {
        let handler = VNImageRequestHandler(cvPixelBuffer: pixelBuffer, options: [:])
        guard (try? handler.perform([opticalFlowRequest])) != nil else {
            return nil
        }
        return opticalFlowRequest.results?.first?.pixelBuffer
    }

    func captureOutput(
        _ output: AVCaptureOutput,
        didOutput sampleBuffer: CMSampleBuffer,
        from connection: AVCaptureConnection
    ) {
        if isFinished() {
            return
        }
        guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
            return
        }
        let sampleTime = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        let motionPixelBuffer = computeOpticalFlow(from: pixelBuffer)
        previewRenderer?.enqueue(
            pixelBuffer: pixelBuffer,
            sampleTime: sampleTime,
            motionPixelBuffer: motionPixelBuffer
        )
        guard (try? requestHandler.perform([barcodeRequest], on: pixelBuffer)) != nil else {
            return
        }
        guard let observations = barcodeRequest.results else {
            return
        }
        for observation in observations {
            guard let value = observation.payloadStringValue, !value.isEmpty else {
                continue
            }
            finish(with: value)
            return
        }
    }

#if os(macOS)
    private func showPreviewOnMain() {
        guard let hostView = (NSApp.keyWindow ?? NSApp.mainWindow)?.contentView,
              let device = MTLCreateSystemDefaultDevice() else {
            finish(with: nil)
            return
        }
        if previewHostView !== hostView {
            hidePreviewOnMain()
        }
        if let overlay = previewOverlayView {
            if overlay.superview == nil {
                hostView.addSubview(overlay)
            }
            return
        }

        let overlay = NSView(frame: hostView.bounds)
        overlay.autoresizingMask = [.width, .height]
        overlay.wantsLayer = true
        overlay.layer?.backgroundColor = NSColor.black.cgColor

        let previewView = MTKView(frame: overlay.bounds, device: device)
        let displayFPS = preferredDisplayFrameRate(hostView: hostView)
        let backingScale = hostView.window?.screen?.backingScaleFactor
            ?? NSScreen.main?.backingScaleFactor
            ?? 1.0
        previewView.translatesAutoresizingMaskIntoConstraints = false
        previewView.autoresizingMask = [.width, .height]
        previewView.colorPixelFormat = .bgra8Unorm
        previewView.clearColor = MTLClearColorMake(0, 0, 0, 1)
        previewView.preferredFramesPerSecond = displayFPS
        previewView.enableSetNeedsDisplay = false
        previewView.isPaused = false
        previewView.framebufferOnly = false
        previewView.autoResizeDrawable = true
        previewView.layer?.contentsScale = backingScale
        previewView.drawableSize = CGSize(
            width: max(1, overlay.bounds.width * backingScale),
            height: max(1, overlay.bounds.height * backingScale)
        )
        overlay.addSubview(previewView)

        NSLayoutConstraint.activate([
            previewView.leadingAnchor.constraint(equalTo: overlay.leadingAnchor),
            previewView.trailingAnchor.constraint(equalTo: overlay.trailingAnchor),
            previewView.topAnchor.constraint(equalTo: overlay.topAnchor),
            previewView.bottomAnchor.constraint(equalTo: overlay.bottomAnchor),
        ])

        guard let renderer = MetalFXCameraRenderer(
            view: previewView,
            targetFrameRate: Double(displayFPS)
        ) else {
            finish(with: nil)
            return
        }
        NSLog("[QRScanner] display refresh target fps=%d", displayFPS)
        previewView.delegate = renderer

        let closeButton = NSButton(title: "Cancel", target: self, action: #selector(cancelFromPreview(_:)))
        closeButton.bezelStyle = .rounded
        closeButton.font = .systemFont(ofSize: 13)
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(closeButton)

        let hint = NSTextField(labelWithString: "Point your camera at the QR code")
        hint.textColor = .white
        hint.font = .systemFont(ofSize: 13)
        hint.backgroundColor = .clear
        hint.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(hint)

        NSLayoutConstraint.activate([
            closeButton.topAnchor.constraint(equalTo: overlay.topAnchor, constant: 16),
            closeButton.trailingAnchor.constraint(equalTo: overlay.trailingAnchor, constant: -16),
            hint.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
            hint.bottomAnchor.constraint(equalTo: overlay.bottomAnchor, constant: -24),
        ])

        hostView.addSubview(overlay)
        previewHostView = hostView
        previewOverlayView = overlay
        self.previewView = previewView
        previewRenderer = renderer
    }

    private func hidePreviewOnMain() {
        previewView?.delegate = nil
        previewOverlayView?.removeFromSuperview()
        previewOverlayView = nil
        previewHostView = nil
        previewView = nil
    }

#endif

#if os(iOS)
    private func showPreviewOnMain() {
        guard let device = MTLCreateSystemDefaultDevice() else {
            finish(with: nil)
            return
        }
        let activeScene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
        let scene = activeScene
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        guard let scene else {
            finish(with: nil)
            return
        }
        let keyWindow = scene.windows.first(where: \.isKeyWindow) ?? scene.windows.first
        guard let hostView = keyWindow?.rootViewController?.view else {
            finish(with: nil)
            return
        }

        if previewHostView !== hostView {
            hidePreviewOnMain()
        }
        if let overlay = previewOverlayView {
            if overlay.superview == nil {
                hostView.addSubview(overlay)
            }
            return
        }

        let overlay = UIView(frame: hostView.bounds)
        overlay.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        overlay.backgroundColor = .black

        let previewView = MTKView(frame: overlay.bounds, device: device)
        let displayFPS = preferredDisplayFrameRate(scene: scene)
        let screenScale = scene.screen.nativeScale
        previewView.translatesAutoresizingMaskIntoConstraints = false
        previewView.colorPixelFormat = .bgra8Unorm
        previewView.clearColor = MTLClearColorMake(0, 0, 0, 1)
        previewView.preferredFramesPerSecond = displayFPS
        previewView.enableSetNeedsDisplay = false
        previewView.isPaused = false
        previewView.framebufferOnly = false
        previewView.autoResizeDrawable = true
        previewView.contentScaleFactor = screenScale
        previewView.drawableSize = CGSize(
            width: max(1, overlay.bounds.width * screenScale),
            height: max(1, overlay.bounds.height * screenScale)
        )
        overlay.addSubview(previewView)

        NSLayoutConstraint.activate([
            previewView.leadingAnchor.constraint(equalTo: overlay.leadingAnchor),
            previewView.trailingAnchor.constraint(equalTo: overlay.trailingAnchor),
            previewView.topAnchor.constraint(equalTo: overlay.topAnchor),
            previewView.bottomAnchor.constraint(equalTo: overlay.bottomAnchor),
        ])

        guard let renderer = MetalFXCameraRenderer(
            view: previewView,
            targetFrameRate: Double(displayFPS)
        ) else {
            finish(with: nil)
            return
        }
        NSLog("[QRScanner] display refresh target fps=%d", displayFPS)
        previewView.delegate = renderer

        let closeButton = UIButton(type: .system)
        closeButton.setTitle("Cancel", for: .normal)
        closeButton.tintColor = .white
        closeButton.backgroundColor = UIColor.black.withAlphaComponent(0.5)
        closeButton.layer.cornerRadius = 10
        closeButton.titleLabel?.font = .systemFont(ofSize: 14)
        closeButton.contentEdgeInsets = UIEdgeInsets(top: 8, left: 14, bottom: 8, right: 14)
        closeButton.addTarget(self, action: #selector(cancelFromPreview(_:)), for: .touchUpInside)
        closeButton.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(closeButton)

        let hint = UILabel()
        hint.text = "Point your camera at the QR code"
        hint.textColor = .white
        hint.font = .systemFont(ofSize: 13)
        hint.translatesAutoresizingMaskIntoConstraints = false
        overlay.addSubview(hint)

        NSLayoutConstraint.activate([
            closeButton.topAnchor.constraint(equalTo: overlay.safeAreaLayoutGuide.topAnchor, constant: 16),
            closeButton.trailingAnchor.constraint(equalTo: overlay.safeAreaLayoutGuide.trailingAnchor, constant: -16),
            hint.centerXAnchor.constraint(equalTo: overlay.centerXAnchor),
            hint.bottomAnchor.constraint(equalTo: overlay.safeAreaLayoutGuide.bottomAnchor, constant: -24),
        ])

        hostView.addSubview(overlay)
        previewHostView = hostView
        previewOverlayView = overlay
        self.previewView = previewView
        previewRenderer = renderer
    }

    private func hidePreviewOnMain() {
        previewView?.delegate = nil
        previewOverlayView?.removeFromSuperview()
        previewOverlayView = nil
        previewHostView = nil
        previewView = nil
    }

#endif

#if os(macOS)
    private func preferredDisplayFrameRate(hostView: NSView) -> Int {
        let screen = hostView.window?.screen ?? NSScreen.main
        let fps = screen?.maximumFramesPerSecond ?? 60
        return max(1, fps)
    }
#endif

#if os(iOS)
    private func preferredDisplayFrameRate(scene: UIWindowScene) -> Int {
        max(1, scene.screen.maximumFramesPerSecond)
    }
#endif

    @objc
    private func cancelFromPreview(_ sender: Any?) {
        _ = sender
        finish(with: nil)
    }
}
