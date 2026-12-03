import CoreMedia
import CoreVideo
import Foundation
import Testing
@testable import Playwake

struct PcStreamTests {
    private let iphone15Pro = PcStream.Screen(width: 1179, height: 2556, fps: 120, hdr: true)

    private let auto = PlaywakeCore.Preferences(height: 1080, bitrateMbps: 20, jitterMs: 10, stats: .off,
                                                lanczosUpscale: false, pcStreamHeight: 0, pcFps: 0,
                                                pcBitrateMbps: 0, pcHdr: true)

    @Test func autoIsTheDefaultAndTakesTheScreensSizeRateAndHdrInHevc() throws {
        let panel = PcStream.panel(auto, screen: iphone15Pro, hevc: true)
        #expect([panel.width, panel.height, panel.fps, panel.bitrate_kbps] == [2552, 1178, 120, 45_000])
        #expect(panel.hevc && panel.hdr)
    }

    @Test func aSetHeightRateBitrateAndHdrOffReachTheCore() throws {
        var set = auto
        (set.pcStreamHeight, set.pcFps, set.pcBitrateMbps, set.pcHdr) = (720, 60, 30, false)
        let panel = PcStream.panel(set, screen: iphone15Pro, hevc: true)
        #expect([panel.width, panel.height, panel.fps, panel.bitrate_kbps] == [1560, 720, 60, 30_000])
        #expect(panel.hevc && !panel.hdr)
    }

    @Test func withoutHevcTheStreamIsH264InSdr() throws {
        let panel = PcStream.panel(auto, screen: iphone15Pro, hevc: false)
        #expect(!panel.hevc && !panel.hdr)
    }

    @Test func interpolationUses720p30SdrWithoutChangingSavedSettings() {
        let interpolated = PcStream.options(auto, screen: iphone15Pro, hevc: true, interpolation: .videoToolbox)
        let panel = PcStream.panel(interpolated)
        #expect([panel.width, panel.height, panel.fps] == [1280, 720, 30])
        #expect(!panel.hdr)
        #expect(PcStream.panel(auto, screen: iphone15Pro, hevc: true).hdr)
    }

    @Test func lsfgKeepsBothAutomaticAndRequestedStreamDimensions() {
        let backend = VideoFrameInterpolation.Backend.lsfg(performance: true, flowScale: 1)
        let native = PcStream.panel(PcStream.options(auto, screen: iphone15Pro, hevc: true, interpolation: backend))
        #expect([native.width, native.height, native.fps] == [2552, 1178, 30])
        #expect(!native.hdr)

        var requested = auto
        requested.pcStreamHeight = 1080
        let smaller = PcStream.panel(PcStream.options(requested, screen: iphone15Pro, hevc: true, interpolation: backend))
        #expect([smaller.width, smaller.height, smaller.fps] == [2344, 1080, 30])
    }

    @Test func safeAreaRoundsDownToAnEncoderAlignedLandscapeSize() {
        let size = PcStream.safePixels(in: CGSize(width: 742, height: 372), scale: 3)
        #expect(size == CGSize(width: 2224, height: 1116))
        let screen = PcStream.Screen(width: UInt32(size.width), height: UInt32(size.height), fps: 120)
        let panel = PcStream.panel(auto, screen: screen, hevc: true)
        #expect([panel.width, panel.height] == [2224, 1116])
    }

    @Test func aScreenShowsHdrWithHeadroomOutsideTheLabsMetalViews() {
        #expect(PcStream.showsHdr(headroom: 8, arguments: []))
        #expect(!PcStream.showsHdr(headroom: 1, arguments: []))
        #expect(!PcStream.showsHdr(headroom: 8, arguments: ["-cametal"]))
        #expect(!PcStream.showsHdr(headroom: 8, arguments: ["-metal"]))
    }

    private func format(bits: Int?) throws -> CMFormatDescription {
        var format: CMFormatDescription?
        let extensions = bits.map { [kCMFormatDescriptionExtension_BitsPerComponent: $0] as CFDictionary }
        CMVideoFormatDescriptionCreate(allocator: nil, codecType: kCMVideoCodecType_HEVC, width: 64, height: 64,
                                       extensions: extensions, formatDescriptionOut: &format)
        return try #require(format)
    }

    @Test func aTenBitStreamDecodesIntoTenBitBuffers() throws {
        #expect(PcPlayer.pixelFormat(for: try format(bits: 10)) == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        #expect(PcPlayer.pixelFormat(for: try format(bits: 8)) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        #expect(PcPlayer.pixelFormat(for: try format(bits: nil)) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
    }

    private func buffer(_ format: OSType) throws -> CVPixelBuffer {
        var buffer: CVPixelBuffer?
        CVPixelBufferCreate(nil, 64, 64, format, nil, &buffer)
        return try #require(buffer)
    }

    private func attachment(_ buffer: CVPixelBuffer, _ key: CFString) -> CFTypeRef? {
        CVBufferCopyAttachment(buffer, key, nil)
    }

    @Test func aTenBitFrameIsTaggedWithWhatTheHostSends() throws {
        let frame = try buffer(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        let mastering = Data(repeating: 1, count: 24), light = Data([3, 232, 1, 144])
        PcPlayer.tag(frame, .hdr(mastering: mastering, light: light))
        #expect(attachment(frame, kCVImageBufferTransferFunctionKey) as? String
                == kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ as String)
        #expect(attachment(frame, kCVImageBufferColorPrimariesKey) as? String
                == kCVImageBufferColorPrimaries_ITU_R_2020 as String)
        #expect(attachment(frame, kCVImageBufferYCbCrMatrixKey) as? String == kCVImageBufferYCbCrMatrix_ITU_R_2020 as String)
        #expect(attachment(frame, kCVImageBufferMasteringDisplayColorVolumeKey) as? Data == mastering)
        #expect(attachment(frame, kCVImageBufferContentLightLevelInfoKey) as? Data == light)
        // The host went back to SDR: BT.709, without the HDR metadata.
        PcPlayer.tag(frame, .sdr)
        #expect(attachment(frame, kCVImageBufferTransferFunctionKey) as? String
                == kCVImageBufferTransferFunction_ITU_R_709_2 as String)
        #expect(attachment(frame, kCVImageBufferMasteringDisplayColorVolumeKey) == nil)
        #expect(attachment(frame, kCVImageBufferContentLightLevelInfoKey) == nil)
    }

    @Test func eightBitFramesAndFramesBeforeTheHostSaidKeepTheirTags() throws {
        let sdr = try buffer(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        PcPlayer.tag(sdr, .hdr(mastering: nil, light: nil))
        #expect(attachment(sdr, kCVImageBufferTransferFunctionKey) == nil)
        let early = try buffer(kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        PcPlayer.tag(early, .unknown)
        #expect(attachment(early, kCVImageBufferTransferFunctionKey) == nil)
    }

    @Test func theHostsPictureReachesThePlayingStreamAtOnceAndOnlyThatOne() {
        let player = PcPlayer(renderer: LowLatencyVideoRenderer())
        player.session = 7
        PcPlayer.playing = player
        defer { PcPlayer.playing = nil }
        // As the core's stream thread hands it over, before the frames after it.
        let said = { (json: String) in PlaywakeCore.shared.ingest(json) }
        said(#"{"event":"pcHdr","session":6,"hdr":true,"mastering":null,"light":null}"#)
        #expect(player.hostRange == .unknown)
        said(#"{"event":"pcHdr","session":7,"hdr":true,"mastering":[1],"light":null}"#)
        #expect(player.hostRange == .hdr(mastering: Data([1]), light: nil))
        said(#"{"event":"pcHdr","session":7,"hdr":false,"mastering":null,"light":null}"#)
        #expect(player.hostRange == .sdr)
    }

    @Test func theHdrEventBringsTheHostsMetadata() {
        let event = PlaywakeCore.event(#"{"event":"pcHdr","session":3,"hdr":true,"mastering":[1,2],"light":null}"#)
        guard case .pcHdr(let session, let hdr, let mastering, let light) = event else {
            Issue.record("not a pcHdr event: \(String(describing: event))")
            return
        }
        #expect(session == 3 && hdr && mastering == Data([1, 2]) && light == nil)
    }
}
