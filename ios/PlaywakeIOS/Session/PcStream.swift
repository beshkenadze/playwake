import UIKit
import VideoToolbox

/// The PC stream's setting: a height, a frame rate and a bitrate, each 0 for
/// Auto, and whether HDR is off. The core picks the stream from them and
/// from what this device can do.
enum PcStream {
    static let heightKey = "pcStreamHeight"
    static let fpsKey = "pcStreamFps"
    /// In Mbit/s.
    static let bitrateKey = "pcStreamBitrate"
    static let hdrOffKey = "pcStreamHdrOff"
    /// The bitrates the settings offer besides Auto, in Mbit/s.
    static let bitrates = [10, 20, 30, 50, 80, 100, 150]

    /// A screen in pixels, either orientation, the most frames a second it
    /// shows, and whether it shows HDR.
    struct Screen {
        var width: UInt32
        var height: UInt32
        var fps: UInt32
        var hdr = false
    }

    /// What the core is told: the screen, whether this device decodes HEVC
    /// in hardware, and the setting.
    static func options(_ defaults: UserDefaults = .standard, screen: Screen,
                        hevc: Bool = decodesHevc) -> pw_pc_options {
        pw_pc_options(screen_width: screen.width, screen_height: screen.height, screen_fps: screen.fps,
                      hevc: hevc, hdr_screen: screen.hdr,
                      height: UInt32(clamping: defaults.integer(forKey: heightKey)),
                      fps: UInt32(clamping: defaults.integer(forKey: fpsKey)),
                      bitrate_mbps: UInt32(clamping: defaults.integer(forKey: bitrateKey)),
                      hdr_off: defaults.bool(forKey: hdrOffKey))
    }

    /// The stream from a PC that encodes HEVC and HDR.
    static func panel(_ defaults: UserDefaults = .standard, screen: Screen, hevc: Bool = decodesHevc) -> pw_panel {
        var options = options(defaults, screen: screen, hevc: hevc)
        return pw_pc_panel(&options)
    }

    /// HEVC, 10-bit too, in hardware: every Apple device Playwake runs on.
    static var decodesHevc: Bool { VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC) }

    /// The screen the app's window is on; zeros without a window.
    @MainActor static var screen: Screen {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let screen = (scenes.first { $0.activationState == .foregroundActive } ?? scenes.first)?.screen else {
            return Screen(width: 0, height: 0, fps: 0)
        }
        return Screen(width: UInt32(screen.nativeBounds.width), height: UInt32(screen.nativeBounds.height),
                      fps: UInt32(clamping: screen.maximumFramesPerSecond),
                      hdr: showsHdr(headroom: screen.potentialEDRHeadroom,
                                    arguments: ProcessInfo.processInfo.arguments))
    }

    /// A screen shows HDR when it has headroom above SDR white. The lab's
    /// Metal views (`-cametal`, `-metal`) draw 8-bit SDR only.
    static func showsHdr(headroom: CGFloat, arguments: [String]) -> Bool {
        headroom > 1 && !arguments.contains("-cametal") && !arguments.contains("-metal")
    }
}
