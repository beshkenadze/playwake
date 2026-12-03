import CoreVideo
import Metal
import WebRTC

/// Adapts the stream's NV12 IOSurfaces to the LSFGCore RGB pass graph and back.
/// All methods are called by the interpolation worker, one pair at a time.
final class LSFGFrameProcessor {
    private let device: MTLDevice
    private let queue: MTLCommandQueue
    private let unpack: MTLComputePipelineState
    private let pack: MTLComputePipelineState
    private let settings: LSFGSettings
    private let kernels: LSFGKernels
    private var generator: LSFG31?
    private var outputPools: [OSType: CVPixelBufferPool] = [:]
    private var lastSourceAt: CFTimeInterval?

    init(device: MTLDevice, performance: Bool, flowScale: Float) throws {
        self.device = device
        var settings = LSFGSettings()
        settings.performance = performance
        settings.flowScale = flowScale
        let ids = LSFG31Shaders.allIDs(fp16: settings.fp16, performance: performance)
        let kernels = try LSFGKernels(pack: LSFGPack.installed(), ids: ids, device: device)
        let library = try device.makeLibrary(source: Self.conversionShaders, options: nil)
        guard let queue = device.makeCommandQueue(),
              let unpack = library.makeFunction(name: "lsfgUnpackNV12"),
              let pack = library.makeFunction(name: "lsfgPackNV12") else { throw LSFGError.metal("LSFG pixel conversion") }
        self.queue = queue
        self.unpack = try device.makeComputePipelineState(function: unpack)
        self.pack = try device.makeComputePipelineState(function: pack)
        self.settings = settings
        self.kernels = kernels
    }

    func process(_ previous: VideoFrameInterpolation.Frame, _ current: VideoFrameInterpolation.Frame,
                 _ done: @escaping (RTCVideoFrame?) -> Void) {
        do {
            done(try generate(previous, current))
        } catch {
            LabLog.write("LSFG interpolation: \(error.localizedDescription)")
            done(nil)
        }
    }

    private func generate(_ previous: VideoFrameInterpolation.Frame, _ current: VideoFrameInterpolation.Frame) throws -> RTCVideoFrame {
        guard let b = (current.video.buffer as? RTCCVPixelBuffer)?.pixelBuffer,
              let input = CAMetalVideoSink.surfacePlanes(b, device: device, usage: .shaderRead),
              let command = queue.makeCommandBuffer() else { throw LSFGError.metal("LSFG input surface") }
        let format = CVPixelBufferGetPixelFormatType(b)
        let width = CVPixelBufferGetWidth(b), height = CVPixelBufferGetHeight(b)
        var generator = try makeGenerator(width: width, height: height)
        defer { self.generator = generator }
        let destination = try outputBuffer(format: format, width: width, height: height)
        guard let output = CAMetalVideoSink.surfacePlanes(destination, device: device, usage: .shaderWrite) else {
            throw LSFGError.metal("LSFG output surface")
        }
        CVBufferPropagateAttachments(b, destination)
        var videoRange: UInt32 = format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ? 1 : 0

        if lastSourceAt != previous.receivedAt {
            guard let a = (previous.video.buffer as? RTCCVPixelBuffer)?.pixelBuffer,
                  let prior = CAMetalVideoSink.surfacePlanes(a, device: device, usage: .shaderRead) else {
                throw LSFGError.metal("LSFG previous surface")
            }
            // LSFG's feature history has three slots. Seed two with the prior
            // image when a reconfiguration or a slow frame broke the sequence.
            generator.resetHistory()
            for _ in 0..<2 {
                let target = generator.nextInput
                try convert(command, unpack, [prior.luma, prior.chroma, target], size: target, videoRange: &videoRange)
                try generator.encode(into: command, generate: false)
            }
        }
        let target = generator.nextInput
        try convert(command, unpack, [input.luma, input.chroma, target], size: target, videoRange: &videoRange)
        try generator.encode(into: command)
        try convert(command, pack, [generator.outputs[0], output.luma, output.chroma], size: output.chroma, videoRange: &videoRange)
        command.commit()
        // Keep decoder surfaces and the current frame alive until Metal stops reading them.
        withExtendedLifetime((previous, current)) { command.waitUntilCompleted() }
        guard command.status == .completed else { throw command.error ?? LSFGError.metal("LSFG GPU work failed") }
        lastSourceAt = current.receivedAt
        let first = previous.video.timeStampNs
        let second = current.video.timeStampNs
        return RTCVideoFrame(buffer: RTCCVPixelBuffer(pixelBuffer: destination), rotation: current.video.rotation,
                             timeStampNs: first + (second - first) / 2)
    }

    private func convert(_ command: MTLCommandBuffer, _ pipeline: MTLComputePipelineState, _ textures: [MTLTexture],
                         size: MTLTexture, videoRange: inout UInt32) throws {
        guard let encoder = command.makeComputeCommandEncoder() else { throw LSFGError.metal("LSFG conversion encoder") }
        encoder.setComputePipelineState(pipeline)
        encoder.setTextures(textures.map(Optional.some), range: 0..<textures.count)
        encoder.setBytes(&videoRange, length: MemoryLayout<UInt32>.size, index: 0)
        encoder.dispatchThreads(MTLSize(width: size.width, height: size.height, depth: 1),
                                threadsPerThreadgroup: MTLSize(width: 16, height: 8, depth: 1))
        encoder.endEncoding()
    }

    private func makeGenerator(width: Int, height: Int) throws -> LSFG31 {
        if let generator, generator.width == width && generator.height == height { return generator }
        let generator = try LSFG31(width: width, height: height, settings: settings, kernels: kernels)
        outputPools.removeAll()
        lastSourceAt = nil
        return generator
    }

    private func outputBuffer(format: OSType, width: Int, height: Int) throws -> CVPixelBuffer {
        if outputPools[format] == nil {
            let attributes: [String: Any] = [
                kCVPixelBufferPixelFormatTypeKey as String: format,
                kCVPixelBufferWidthKey as String: width,
                kCVPixelBufferHeightKey as String: height,
                kCVPixelBufferIOSurfacePropertiesKey as String: [String: Int](),
                kCVPixelBufferMetalCompatibilityKey as String: true,
            ]
            var pool: CVPixelBufferPool?
            CVPixelBufferPoolCreate(nil, nil, attributes as CFDictionary, &pool)
            outputPools[format] = pool
        }
        var buffer: CVPixelBuffer?
        guard let pool = outputPools[format], CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer) == kCVReturnSuccess,
              let buffer else { throw LSFGError.metal("LSFG output buffer allocation") }
        return buffer
    }

    private static let conversionShaders = """
    #include <metal_stdlib>
    using namespace metal;

    kernel void lsfgUnpackNV12(texture2d<float, access::read> y [[texture(0)]],
                               texture2d<float> uv [[texture(1)]],
                               texture2d<float, access::write> rgb [[texture(2)]],
                               constant uint &videoRange [[buffer(0)]], uint2 xy [[thread_position_in_grid]]) {
        constexpr sampler linear(filter::linear, address::clamp_to_edge);
        float2 position = (float2(xy) + 0.5) / float2(y.get_width(), y.get_height());
        float luma = y.read(xy).r;
        float2 chroma = uv.sample(linear, position).rg - (videoRange ? 128.0 / 255.0 : 0.5);
        if (videoRange) {
            luma = (luma * 255.0 - 16.0) / 219.0;
            chroma *= 255.0 / 224.0;
        }
        rgb.write(float4(saturate(luma + float3(1.5748 * chroma.y,
                   -0.187324 * chroma.x - 0.468124 * chroma.y, 1.8556 * chroma.x)), 1), xy);
    }

    kernel void lsfgPackNV12(texture2d<float, access::read> rgb [[texture(0)]],
                             texture2d<float, access::write> y [[texture(1)]],
                             texture2d<float, access::write> uv [[texture(2)]],
                             constant uint &videoRange [[buffer(0)]], uint2 xy [[thread_position_in_grid]]) {
        float2 chroma = 0;
        for (uint j = 0; j < 2; ++j) {
            for (uint i = 0; i < 2; ++i) {
                uint2 position = xy * 2 + uint2(i, j);
                float3 color = rgb.read(position).rgb;
                float luma = dot(color, float3(0.2126, 0.7152, 0.0722));
                chroma += float2((color.b - luma) / 1.8556, (color.r - luma) / 1.5748);
                y.write(float4(videoRange ? (16.0 + 219.0 * luma) / 255.0 : luma), position);
            }
        }
        chroma *= 0.25;
        uv.write(float4(videoRange ? (128.0 + 224.0 * chroma) / 255.0 : 0.5 + chroma, 0, 1), xy);
    }
    """
}
