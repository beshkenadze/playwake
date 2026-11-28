import UIKit

/// The PC stream's setting: a height and a frame rate, each 0 for the
/// screen's own (Auto). The core picks the stream from them and the screen.
enum PcStream {
    static let heightKey = "pcStreamHeight"
    static let fpsKey = "pcStreamFps"

    /// A screen in pixels, either orientation, and the most frames a second it shows.
    struct Screen {
        var width: UInt32
        var height: UInt32
        var fps: UInt32
    }

    static func panel(_ defaults: UserDefaults = .standard, screen: Screen) -> pw_panel {
        pw_pc_panel(screen.width, screen.height, screen.fps,
                    UInt32(clamping: defaults.integer(forKey: heightKey)),
                    UInt32(clamping: defaults.integer(forKey: fpsKey)))
    }

    /// The screen the app's window is on; zeros without a window.
    @MainActor static var screen: Screen {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let screen = (scenes.first { $0.activationState == .foregroundActive } ?? scenes.first)?.screen else {
            return Screen(width: 0, height: 0, fps: 0)
        }
        return Screen(width: UInt32(screen.nativeBounds.width), height: UInt32(screen.nativeBounds.height),
                      fps: UInt32(clamping: screen.maximumFramesPerSecond))
    }
}
