import AppKit
import Sparkle

/// Sparkle has no Mac Catalyst build, so the Catalyst app loads this AppKit
/// bundle and calls it through the Objective-C runtime (see MacUpdater).
@objc(PlaywakeMacUpdater)
final class PlaywakeMacUpdater: NSObject {
    private let controller = SPUStandardUpdaterController(
        startingUpdater: true, updaterDelegate: nil, userDriverDelegate: nil)

    @objc func checkForUpdates() {
        controller.checkForUpdates(nil)
    }
}
