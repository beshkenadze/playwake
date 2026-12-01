import AppKit
import QuartzCore

/// Bind to the physical screen. The Catalyst window's clock can run at 60 Hz
/// even while the screen itself is running at 120 Hz.
@MainActor
@objc(PlaywakeMacDisplayClock)
final class PlaywakeMacDisplayClock: NSObject {
    private var screen: NSScreen? {
        let application = NSApplication.shared
        let window = application.keyWindow ?? application.windows.first { $0.canBecomeKey }
        guard let window else { return nil }
        let center = CGPoint(x: window.frame.midX, y: window.frame.midY)
        return NSScreen.screens.first { $0.frame.contains(center) } ?? window.screen
    }

    @objc func screenNumber() -> NSNumber? {
        screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber
    }

    @objc func maximumFramesPerSecond() -> NSNumber? {
        screen.map { NSNumber(value: $0.maximumFramesPerSecond) }
    }

    @objc(displayLinkForTarget:selectorName:)
    func displayLink(target: AnyObject, selectorName: String) -> CADisplayLink? {
        guard let screen else { return nil }
        #if DEBUG
        NSLog("Playwake clock on %@ (maximum %ld Hz)", screen.localizedName, screen.maximumFramesPerSecond)
        #endif
        return screen.displayLink(target: target, selector: NSSelectorFromString(selectorName))
    }
}
