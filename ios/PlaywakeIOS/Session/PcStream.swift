import UIKit
import VideoToolbox

/// The PC stream from the shared preferences (a height, a frame rate and a
/// bitrate, each 0 for Auto, and HDR) and from what this device can do; the
/// core picks it.
enum PcStream {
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
    static func options(_ prefs: PlaywakeCore.Preferences, screen: Screen,
                        hevc: Bool = decodesHevc, interpolation: VideoFrameInterpolation.Backend? = nil) -> pw_pc_options {
        pw_pc_options(screen_width: screen.width, screen_height: screen.height, screen_fps: screen.fps,
                      hevc: hevc, hdr_screen: screen.hdr, height: prefs.pcStreamHeight, fps: prefs.pcFps,
                      bitrate_mbps: prefs.pcBitrateMbps, hdr_off: !prefs.pcHdr,
                      frame_interpolation: interpolation != nil,
                      interpolation_native_size: interpolation?.usesNativeSize == true)
    }

    /// The stream from a PC that encodes HEVC and HDR.
    static func panel(_ prefs: PlaywakeCore.Preferences, screen: Screen, hevc: Bool = decodesHevc) -> pw_panel {
        panel(options(prefs, screen: screen, hevc: hevc))
    }

    static func panel(_ input: pw_pc_options) -> pw_panel {
        var options = input
        return pw_pc_panel(&options)
    }

    /// HEVC, 10-bit too, in hardware: every Apple device Playwake runs on.
    static var decodesHevc: Bool { VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC) }

    /// The screen the app's window is on; zeros without a window.
    @MainActor static var screen: Screen {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else {
            return Screen(width: 0, height: 0, fps: 0)
        }
        let screen = scene.screen
        var size = screen.nativeBounds.size
        #if !targetEnvironment(macCatalyst)
        if let frame = scene.keyWindow?.safeAreaLayoutGuide.layoutFrame, !frame.isEmpty {
            size = safePixels(in: frame.size, scale: screen.nativeScale)
        }
        #endif
        return Screen(width: UInt32(size.width), height: UInt32(size.height),
                      fps: UInt32(clamping: screen.maximumFramesPerSecond),
                      hdr: showsHdr(headroom: screen.potentialEDRHeadroom,
                                    arguments: ProcessInfo.processInfo.arguments))
    }

    /// Round down so an encoder-aligned landscape frame stays inside the safe area.
    static func safePixels(in size: CGSize, scale: CGFloat) -> CGSize {
        let width = (max(size.width, size.height) * scale / 8).rounded(.down) * 8
        let height = (min(size.width, size.height) * scale / 2).rounded(.down) * 2
        return CGSize(width: width, height: height)
    }

    /// A screen shows HDR when it has headroom above SDR white. The lab's
    /// Metal views (`-cametal`, `-metal`) draw 8-bit SDR only.
    static func showsHdr(headroom: CGFloat, arguments: [String]) -> Bool {
        headroom > 1 && !arguments.contains("-cametal") && !arguments.contains("-metal")
    }
}
