#if targetEnvironment(macCatalyst)
import Foundation

/// Sparkle updates for the Mac build. Sparkle has no Mac Catalyst build, so it
/// lives in the AppKit bundle PlaywakeMacUpdater inside Contents/PlugIns.
enum MacUpdater {
    private static let updater: NSObject? = {
        #if DEBUG
        // A development build must never replace itself with a release.
        return nil
        #else
        guard let url = Bundle.main.builtInPlugInsURL?.appendingPathComponent("PlaywakeMacUpdater.bundle"),
              let bundle = Bundle(url: url), bundle.load(),
              let type = bundle.principalClass as? NSObject.Type
        else { return nil }
        return type.init()
        #endif
    }()

    static var isAvailable: Bool { updater != nil }

    /// Starts Sparkle's scheduled checks; call once on the main thread.
    static func start() { _ = updater }

    static func checkForUpdates() {
        updater?.perform(NSSelectorFromString("checkForUpdates"))
    }
}
#endif
