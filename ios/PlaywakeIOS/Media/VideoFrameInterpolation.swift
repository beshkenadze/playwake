import CoreMedia
import CoreVideo
import Foundation
import Metal
import QuartzCore
import VideoToolbox
import WebRTC

enum FrameInterpolationMode: Hashable {
    case off, videoToolbox, lsfgPerformance, lsfgQuality

    var title: String {
        switch self {
        case .off: "Off"
        case .videoToolbox: "VideoToolbox"
        case .lsfgPerformance: "LSFG · Performance"
        case .lsfgQuality: "LSFG · Quality"
        }
    }

    var usesLSFG: Bool { self == .lsfgPerformance || self == .lsfgQuality }
}

/// A bounded queue between the interpolator and the display link. The ordinary
/// Metal path is used while the processor starts and for unsupported streams.
final class VideoFrameInterpolation {
    struct Frame {
        let video: RTCVideoFrame
        let receivedAt: CFTimeInterval
        let displayAt: CFTimeInterval
        var generated = false
    }

    static var sourceFps: Double { Double(pw_interpolation_source_fps()) }
    static var xboxFps: Double { Double(pw_xbox_fps()) }
    static let sourceWidth = 1280
    static let sourceHeight: UInt32 = 720

    static func supportsSourceRate(_ fps: Double) -> Bool { fps == sourceFps || fps == xboxFps }

    static let videoToolboxSupported: Bool = {
        #if !targetEnvironment(simulator)
        if #available(iOS 26.0, macOS 26.0, *), VTLowLatencyFrameInterpolationConfiguration.isSupported {
            if #available(iOS 27.0, macOS 27.0, *) {
                let dimension = VTLowLatencyFrameInterpolationConfiguration.maximumDimension(forSpatialScaleFactor: 1) ?? 0
                let pixels = VTLowLatencyFrameInterpolationConfiguration.maximumPixelCount(forSpatialScaleFactor: 1) ?? 0
                return dimension >= 1280 && pixels >= 1280 * 720
            }
            return true
        }
        #endif
        return false
    }()

    enum Backend {
        case videoToolbox
        case lsfg(performance: Bool, flowScale: Float)

        var usesNativeSize: Bool {
            if case .lsfg = self { return true }
            return false
        }

        var title: String {
            switch self {
            case .videoToolbox: "VideoToolbox"
            case .lsfg(let performance, _): performance ? "LSFG Performance" : "LSFG Quality"
            }
        }
    }

    private typealias ProcessPair = (Frame, Frame, @escaping (RTCVideoFrame?) -> Void) -> Void
    private let worker = DispatchQueue(label: "io.playwake.interpolate", qos: .userInitiated)
    private let lock = NSLock()
    private var prepare: (() throws -> ProcessPair)?
    private var processPair: ProcessPair?
    private var previous: Frame?
    private var pending: [Frame] = []
    private var processing = false
    private var presenting = false
    private var displayHz = 0.0
    private var epoch = 0
    private var generationWindow = CACurrentMediaTime()
    private var generationTimes: [Double] = []

    private let backend: Backend

    init?(backend: Backend, device: MTLDevice) {
        self.backend = backend
        switch backend {
        case .videoToolbox:
            #if !targetEnvironment(simulator)
            if #available(iOS 26.0, macOS 26.0, *), Self.videoToolboxSupported {
                prepare = { try FrameProcessor().process }
            }
            #endif
        case .lsfg(let performance, let flowScale):
            if LSFGPack.isSupported {
                prepare = { try LSFGFrameProcessor(device: device, performance: performance, flowScale: flowScale).process }
            }
        }
        guard prepare != nil else { return nil }
    }

    /// Returns true when the display link owns this frame's presentation.
    func enqueue(_ frame: RTCVideoFrame, receivedAt: CFTimeInterval, fps: Double) -> Bool {
        guard Self.supportsSourceRate(fps),
              let buffer = (frame.buffer as? RTCCVPixelBuffer)?.pixelBuffer,
              CVPixelBufferGetIOSurface(buffer) != nil else {
            reset()
            return false
        }
        let width = CVPixelBufferGetWidth(buffer), height = CVPixelBufferGetHeight(buffer)
        // The NV12 conversion processes a 2×2 luma block per chroma sample.
        guard width >= 2, height >= 2, width.isMultiple(of: 2), height.isMultiple(of: 2),
              backend.usesNativeSize || (width == Self.sourceWidth && height == Self.sourceHeight) else {
            reset()
            return false
        }
        let format = CVPixelBufferGetPixelFormatType(buffer)
        guard format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
              format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange else {
            reset()
            return false
        }

        lock.lock()
        defer { lock.unlock() }
        let sourceRate = UInt32(fps)
        guard pw_interpolation_refresh_supported(sourceRate, displayHz) else { return false }
        guard let processPair else {
            if let prepare {
                self.prepare = nil
                worker.async { [weak self] in
                    do {
                        let process = try prepare()
                        guard let self else { return }
                        self.lock.lock()
                        self.processPair = process
                        self.lock.unlock()
                        LabLog.write("frame interpolation ready (\(self.backend.title), \(width)×\(height), \(sourceRate) → \(sourceRate * 2))")
                    } catch {
                        LabLog.write("frame interpolation startup failed: \(error)")
                    }
                }
            }
            return false
        }

        if let prior = previous, let priorBuffer = (prior.video.buffer as? RTCCVPixelBuffer)?.pixelBuffer,
           CVPixelBufferGetWidth(priorBuffer) != width || CVPixelBufferGetHeight(priorBuffer) != height {
            clearFrames()
        }
        let prior = previous
        let timing = pw_interpolation_times(receivedAt, prior?.receivedAt ?? 0, prior?.displayAt ?? 0,
                                           sourceRate, displayHz >= 90 ? 1 : 0)
        let current = Frame(video: frame, receivedAt: receivedAt, displayAt: timing.real)
        previous = current
        pending.append(current)
        let limit = 2 * Int(pw_pacing_queue_limit())
        if pending.count > limit { pending.removeFirst(pending.count - limit) }
        if !processing, let prior, timing.midpoint > 0, prior.video.rotation == frame.rotation,
           (prior.video.buffer as? RTCCVPixelBuffer).map({ CVPixelBufferGetPixelFormatType($0.pixelBuffer) }) == format {
            processing = true
            let epoch = self.epoch
            worker.async { [weak self] in
                let start = CACurrentMediaTime()
                processPair(prior, current) { video in
                    self?.finish(video, midpoint: timing.midpoint, endpoint: current, epoch: epoch, startedAt: start)
                }
            }
        }
        return true
    }

    private func finish(_ video: RTCVideoFrame?, midpoint: CFTimeInterval, endpoint: Frame, epoch: Int,
                        startedAt: CFTimeInterval) {
        lock.lock()
        defer { lock.unlock() }
        processing = false
        guard epoch == self.epoch else { return }
        guard let video else {
            processPair = nil
            clearFrames()
            LabLog.write("frame interpolation disabled after a processing failure")
            return
        }
        let finishedAt = CACurrentMediaTime()
        // If the endpoint already left, this result was too late to show.
        if let index = pending.firstIndex(where: { $0.receivedAt == endpoint.receivedAt && !$0.generated }) {
            pending.insert(Frame(video: video, receivedAt: endpoint.receivedAt, displayAt: midpoint, generated: true), at: index)
        }
        generationTimes.append((finishedAt - startedAt) * 1000)
        let elapsed = finishedAt - generationWindow
        if elapsed >= 5 {
            let sorted = generationTimes.sorted()
            LabLog.write(String(format: "frame interpolation produced %.1f fps; processing p50 %.2f p95 %.2f ms",
                                Double(sorted.count) / elapsed, sorted[(sorted.count - 1) / 2],
                                sorted[Int((Double(sorted.count) * 0.95).rounded(.up)) - 1]))
            generationWindow = finishedAt
            generationTimes.removeAll(keepingCapacity: true)
        }
    }

    func take(readyAt: CFTimeInterval, submitBy: CFTimeInterval, displayHz: Double, sourceFps: Double) -> Frame? {
        lock.lock()
        defer { lock.unlock() }
        self.displayHz = displayHz
        guard Self.supportsSourceRate(sourceFps), pw_interpolation_refresh_supported(UInt32(sourceFps), displayHz) else {
            if previous != nil || !pending.isEmpty { clearFrames() }
            return nil
        }
        guard !presenting else { return nil }
        // An overdue real frame wins. A real frame that can be submitted
        // early still gives an available midpoint its slot.
        let eligible = pending.lastIndex { !$0.generated && $0.displayAt <= readyAt }
            ?? pending.lastIndex { $0.generated && $0.displayAt <= submitBy }
            ?? pending.lastIndex { $0.displayAt <= submitBy }
        guard let eligible else { return nil }
        let next = pending[eligible]
        pending.removeFirst(eligible + 1)
        presenting = true
        return next
    }

    func didSubmit() {
        lock.lock()
        presenting = false
        lock.unlock()
    }

    func reset() {
        lock.lock()
        clearFrames()
        lock.unlock()
    }

    private func clearFrames() {
        epoch += 1
        previous = nil
        pending.removeAll()
    }
}

#if !targetEnvironment(simulator)
@available(iOS 26.0, macOS 26.0, *)
private final class FrameProcessor {
    private let processor = VTFrameProcessor()
    private let configuration: VTLowLatencyFrameInterpolationConfiguration
    private let transfer: VTPixelTransferSession
    private var sourcePool: CVPixelBufferPool?
    private var outputPools: [OSType: CVPixelBufferPool] = [:]
    private var converted: (at: CFTimeInterval, buffer: CVPixelBuffer)?

    init() throws {
        guard let configuration = VTLowLatencyFrameInterpolationConfiguration(
            frameWidth: 1280, frameHeight: 720, numberOfInterpolatedFrames: 1
        ) else { throw CocoaError(.featureUnsupported) }
        var transfer: VTPixelTransferSession?
        guard VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &transfer) == noErr,
              let transfer else {
            throw CocoaError(.featureUnsupported)
        }
        self.configuration = configuration
        self.transfer = transfer
        try processor.startSession(configuration: configuration)
    }

    deinit { processor.endSession() }

    func process(_ previous: VideoFrameInterpolation.Frame, _ current: VideoFrameInterpolation.Frame,
                 _ done: @escaping (RTCVideoFrame?) -> Void) {
        guard let a = inputBuffer(for: previous), let b = inputBuffer(for: current),
              let destination = outputBuffer(format: CVPixelBufferGetPixelFormatType(b)) else { return done(nil) }
        let aTime = CMTime(seconds: previous.receivedAt, preferredTimescale: 1_000_000_000)
        let bTime = CMTime(seconds: current.receivedAt, preferredTimescale: 1_000_000_000)
        let midpoint = CMTimeMultiplyByRatio(CMTimeAdd(aTime, bTime), multiplier: 1, divisor: 2)
        CVBufferPropagateAttachments(b, destination)
        guard let first = VTFrameProcessorFrame(buffer: a, presentationTimeStamp: aTime),
              let second = VTFrameProcessorFrame(buffer: b, presentationTimeStamp: bTime),
              let output = VTFrameProcessorFrame(buffer: destination, presentationTimeStamp: midpoint),
              let parameters = VTLowLatencyFrameInterpolationParameters(sourceFrame: second, previousFrame: first,
                  interpolationPhase: [0.5], destinationFrames: [output]) else { return done(nil) }
        processor.process(parameters: parameters) { [self] _, error in
            withExtendedLifetime(self) {
                if let error {
                    LabLog.write("VideoToolbox interpolation: \(error)")
                    done(nil)
                } else {
                    done(RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: destination), rotation: current.video.rotation,
                                       timeStampNs: midpoint.value))
                }
            }
        }
    }

    private func inputBuffer(for frame: VideoFrameInterpolation.Frame) -> CVPixelBuffer? {
        guard let input = (frame.video.buffer as? RTCCVPixelBuffer)?.pixelBuffer else { return nil }
        let accepted = configuration.supportedPixelFormats
        if accepted.contains(CVPixelBufferGetPixelFormatType(input)) { return input }
        // WebRTC decodes full-range NV12. Some processors accept video range only.
        let videoRange = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        guard accepted.contains(videoRange) else { return nil }
        if let converted, converted.at == frame.receivedAt { return converted.buffer }
        if sourcePool == nil {
            sourcePool = makePool(configuration.sourcePixelBufferAttributes, format: videoRange)
        }
        guard let buffer = allocate(from: sourcePool),
              VTPixelTransferSessionTransferImage(transfer, from: input, to: buffer) == noErr else { return nil }
        converted = (frame.receivedAt, buffer)
        return buffer
    }

    private func outputBuffer(format: OSType) -> CVPixelBuffer? {
        if outputPools[format] == nil {
            outputPools[format] = makePool(configuration.destinationPixelBufferAttributes, format: format)
        }
        return allocate(from: outputPools[format])
    }

    private func makePool(_ base: [String: any Sendable], format: OSType) -> CVPixelBufferPool? {
        var attributes = base
        attributes[kCVPixelBufferPixelFormatTypeKey as String] = format
        attributes[kCVPixelBufferIOSurfacePropertiesKey as String] = [String: Int]()
        attributes[kCVPixelBufferMetalCompatibilityKey as String] = true
        var pool: CVPixelBufferPool?
        CVPixelBufferPoolCreate(nil, nil, attributes as CFDictionary, &pool)
        return pool
    }

    private func allocate(from pool: CVPixelBufferPool?) -> CVPixelBuffer? {
        guard let pool else { return nil }
        var buffer: CVPixelBuffer?
        CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer)
        return buffer
    }
}
#endif
