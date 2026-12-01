import CoreMedia
import CoreVideo
import Testing
@testable import Playwake

/// A PC stream decodes to video-range NV12 and an Xbox stream to full-range
/// NV12, often at the same size; each needs a format description of its own.
struct VideoFormatTests {
    private func buffer(_ format: OSType, width: Int = 64, height: Int = 64) throws -> CVPixelBuffer {
        var buffer: CVPixelBuffer?
        let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [CFString: Any]()] as CFDictionary
        let status = CVPixelBufferCreate(kCFAllocatorDefault, width, height, format, attributes, &buffer)
        return try #require(status == kCVReturnSuccess ? buffer : nil)
    }

    private func makesSample(_ buffer: CVPixelBuffer, _ description: CMVideoFormatDescription) -> Bool {
        var timing = CMSampleTimingInfo(duration: .invalid, presentationTimeStamp: .zero, decodeTimeStamp: .invalid)
        var sample: CMSampleBuffer?
        return CMSampleBufferCreateReadyWithImageBuffer(allocator: kCFAllocatorDefault, imageBuffer: buffer,
                                                        formatDescription: description, sampleTiming: &timing,
                                                        sampleBufferOut: &sample) == noErr && sample != nil
    }

    @Test func lanczosEnlargesOnlyInsideTheAspectFittedArea() {
        #expect(LanczosVideoScaler.dimensions(width: 1280, height: 720, in: CGSize(width: 1920, height: 1200))
                == CGSize(width: 1920, height: 1080))
        #expect(LanczosVideoScaler.dimensions(width: 1280, height: 720, in: CGSize(width: 1281, height: 800)) == nil)
        #expect(LanczosVideoScaler.dimensions(width: 1280, height: 720, in: CGSize(width: 2000, height: 700)) == nil)
    }

    @Test func aSameSizeBufferOfAnotherFormatGetsItsOwnDescription() throws {
        let pc = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        let xbox = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let first = try #require(LowLatencyVideoRenderer.formatDescription(for: pc, reusing: nil))
        let next = try #require(LowLatencyVideoRenderer.formatDescription(for: xbox, reusing: first))
        #expect(makesSample(xbox, next))
    }

    @Test func aMatchingBufferKeepsTheDescription() throws {
        let one = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let two = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let first = try #require(LowLatencyVideoRenderer.formatDescription(for: one, reusing: nil))
        #expect(LowLatencyVideoRenderer.formatDescription(for: two, reusing: first) === first)
    }

    @Test func aNewSizeGetsItsOwnDescription() throws {
        let small = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
        let large = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, width: 128, height: 128)
        let first = try #require(LowLatencyVideoRenderer.formatDescription(for: small, reusing: nil))
        let next = try #require(LowLatencyVideoRenderer.formatDescription(for: large, reusing: first))
        #expect(makesSample(large, next))
    }
}
