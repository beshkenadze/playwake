import CoreVideo
import Foundation
import MetalPerformanceShaders

/// Scale the decoder's Y and CbCr planes without changing pixel format, colour
/// space, or dynamic range. The existing display layer still presents the frame.
final class LanczosVideoScaler {
    private struct Output: Equatable {
        let width: Int
        let height: Int
        let format: OSType
    }

    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let cache: CVMetalTextureCache
    private let filter: MPSImageLanczosScale
    private let lock = NSLock()
    private var output: Output?
    private var pool: CVPixelBufferPool?
    private lazy var pack10Bit: MTLComputePipelineState? = {
        guard let library = try? device.makeLibrary(source: Self.pack10BitShader, options: nil),
              let function = library.makeFunction(name: "pack10Bit") else { return nil }
        return try? device.makeComputePipelineState(function: function)
    }()
    private var intermediate: [MTLTexture] = []

    init?() {
        guard let device = MTLCreateSystemDefaultDevice(), MPSSupportsMTLDevice(device),
              let queue = device.makeCommandQueue() else { return nil }
        var cache: CVMetalTextureCache?
        guard CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, device, nil, &cache) == kCVReturnSuccess,
              let cache else { return nil }
        self.device = device
        self.queue = queue
        self.cache = cache
        self.filter = MPSImageLanczosScale(device: device)
        self.filter.edgeMode = .clamp
    }

    /// The largest even dimensions within the display area that keep the
    /// source aspect ratio, or no output when this frame already fits at 1:1.
    static func dimensions(width: Int, height: Int, in viewport: CGSize) -> CGSize? {
        guard width > 0, height > 0 else { return nil }
        let scale = min(viewport.width / CGFloat(width), viewport.height / CGFloat(height))
        guard scale.isFinite, scale > 1 else { return nil }
        let scaled = CGSize(width: (CGFloat(width) * scale / 2).rounded(.down) * 2,
                            height: (CGFloat(height) * scale / 2).rounded(.down) * 2)
        return scaled.width > CGFloat(width) && scaled.height > CGFloat(height) ? scaled : nil
    }

    func scale(_ source: CVPixelBuffer, to viewport: CGSize) -> CVPixelBuffer? {
        let format = CVPixelBufferGetPixelFormatType(source)
        let formats: [MTLPixelFormat]
        let wide: Bool
        switch format {
        case kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange:
            formats = [.r8Unorm, .rg8Unorm]
            wide = false
        case kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, kCVPixelFormatType_420YpCbCr10BiPlanarFullRange:
            formats = [.r16Unorm, .rg16Unorm]
            wide = true
        default:
            return nil
        }
        guard let size = Self.dimensions(width: CVPixelBufferGetWidth(source),
                                         height: CVPixelBufferGetHeight(source), in: viewport) else { return nil }

        lock.lock()
        defer { lock.unlock() }
        let config = Output(width: Int(size.width), height: Int(size.height), format: format)
        guard let target = makeBuffer(config, scratchFormats: wide ? formats : []),
              let command = queue.makeCommandBuffer() else { return nil }
        let inputs = formats.enumerated().compactMap {
            texture(source, plane: $0.offset, format: $0.element, usage: .shaderRead)
        }
        let outputs = formats.enumerated().compactMap {
            texture(target, plane: $0.offset, format: $0.element, usage: .shaderWrite)
        }
        guard inputs.count == formats.count, outputs.count == formats.count else { return nil }
        for plane in formats.indices {
            guard let input = CVMetalTextureGetTexture(inputs[plane]),
                  let output = CVMetalTextureGetTexture(outputs[plane]) else { return nil }
            let scaled = wide ? intermediate[plane] : output
            filter.encode(commandBuffer: command, sourceTexture: input, destinationTexture: scaled)
            if wide, !pack(scaled, into: output, on: command) { return nil }
        }

        // AVSampleBufferDisplayLayer has no Metal fence input. Bound the work to
        // this frame, and hand the layer a buffer only after both planes finish.
        command.commit()
        command.waitUntilCompleted()
        withExtendedLifetime((inputs, outputs)) {}
        guard command.status == .completed else { return nil }
        CVBufferRemoveAllAttachments(target)
        CVBufferPropagateAttachments(source, target)
        scaleGeometry(of: target, from: source)
        return target
    }

    private func scaleGeometry(of target: CVPixelBuffer, from source: CVPixelBuffer) {
        let horizontal = Double(CVPixelBufferGetWidth(target)) / Double(CVPixelBufferGetWidth(source))
        let vertical = Double(CVPixelBufferGetHeight(target)) / Double(CVPixelBufferGetHeight(source))
        let aperture = [kCVImageBufferCleanApertureWidthKey as String: horizontal,
                        kCVImageBufferCleanApertureHeightKey as String: vertical,
                        kCVImageBufferCleanApertureHorizontalOffsetKey as String: horizontal,
                        kCVImageBufferCleanApertureVerticalOffsetKey as String: vertical]
        let display = [kCVImageBufferDisplayWidthKey as String: horizontal,
                       kCVImageBufferDisplayHeightKey as String: vertical]
        for (key, scales) in [(kCVImageBufferCleanApertureKey, aperture),
                              (kCVImageBufferPreferredCleanApertureKey, aperture),
                              (kCVImageBufferDisplayDimensionsKey, display)] {
            guard var dimensions = CVBufferCopyAttachment(target, key, nil) as? [String: Double] else { continue }
            for (dimension, scale) in scales {
                if let value = dimensions[dimension] { dimensions[dimension] = value * scale }
            }
            CVBufferSetAttachment(target, key, dimensions as CFDictionary, .shouldPropagate)
        }
    }

    private func makeBuffer(_ config: Output, scratchFormats: [MTLPixelFormat]) -> CVPixelBuffer? {
        if output != config {
            let attributes: [String: Any] = [
                kCVPixelBufferPixelFormatTypeKey as String: config.format,
                kCVPixelBufferWidthKey as String: config.width,
                kCVPixelBufferHeightKey as String: config.height,
                kCVPixelBufferIOSurfacePropertiesKey as String: [:],
                kCVPixelBufferMetalCompatibilityKey as String: true,
            ]
            var newPool: CVPixelBufferPool?
            guard CVPixelBufferPoolCreate(kCFAllocatorDefault, nil, attributes as CFDictionary, &newPool)
                    == kCVReturnSuccess, let newPool else { return nil }
            let newTextures = scratchFormats.enumerated().compactMap { plane, format in
                let divisor = plane == 0 ? 1 : 2
                let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format,
                    width: config.width / divisor, height: config.height / divisor, mipmapped: false)
                descriptor.usage = [.shaderRead, .shaderWrite]
                descriptor.storageMode = .private
                return device.makeTexture(descriptor: descriptor)
            }
            guard newTextures.count == scratchFormats.count else { return nil }
            pool = newPool
            output = config
            intermediate = newTextures
        }
        guard let pool else { return nil }
        // The pacing queue and the layer can both retain frames. If they
        // temporarily hold the pool, show the original instead of growing it.
        let limits = [kCVPixelBufferPoolAllocationThresholdKey as String: 8] as CFDictionary
        var buffer: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBufferWithAuxAttributes(kCFAllocatorDefault, pool, limits, &buffer)
                == kCVReturnSuccess else { return nil }
        return buffer
    }

    private func texture(_ buffer: CVPixelBuffer, plane: Int, format: MTLPixelFormat,
                         usage: MTLTextureUsage) -> CVMetalTexture? {
        var texture: CVMetalTexture?
        let attributes = [kCVMetalTextureUsage as String: usage.rawValue] as CFDictionary
        let status = CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, cache, buffer, attributes, format,
            CVPixelBufferGetWidthOfPlane(buffer, plane), CVPixelBufferGetHeightOfPlane(buffer, plane), plane, &texture)
        return status == kCVReturnSuccess ? texture : nil
    }

    private func pack(_ source: MTLTexture, into output: MTLTexture, on command: MTLCommandBuffer) -> Bool {
        guard let pack10Bit, let encoder = command.makeComputeCommandEncoder() else { return false }
        encoder.setComputePipelineState(pack10Bit)
        encoder.setTexture(source, index: 0)
        encoder.setTexture(output, index: 1)
        let width = pack10Bit.threadExecutionWidth
        encoder.dispatchThreads(MTLSize(width: output.width, height: output.height, depth: 1),
            threadsPerThreadgroup: MTLSize(width: width, height: pack10Bit.maxTotalThreadsPerThreadgroup / width, depth: 1))
        encoder.endEncoding()
        return true
    }

    // Core Video's 10-bit bi-planar formats put the sample in bits 15:6.
    // The filter works on UNORM16, so round back to 10-bit and clear bits 5:0.
    private static let pack10BitShader = """
    #include <metal_stdlib>
    using namespace metal;
    kernel void pack10Bit(texture2d<float, access::read> source [[texture(0)]],
                          texture2d<float, access::write> output [[texture(1)]],
                          uint2 p [[thread_position_in_grid]]) {
        if (p.x >= output.get_width() || p.y >= output.get_height()) return;
        float4 sample = round(source.read(p) * (65535.0 / 64.0));
        output.write(min(sample, 1023.0) * (64.0 / 65535.0), p);
    }
    """
}
