import Foundation
import Testing
@testable import Playwake

struct PcStreamTests {
    private let iphone15Pro = PcStream.Screen(width: 1179, height: 2556, fps: 120)

    @Test func autoIsTheDefaultAndTakesTheScreensSizeAndRate() throws {
        let defaults = try #require(UserDefaults(suiteName: "PcStreamTests.auto"))
        defer { defaults.removePersistentDomain(forName: "PcStreamTests.auto") }
        let panel = PcStream.panel(defaults, screen: iphone15Pro)
        #expect([panel.width, panel.height, panel.fps] == [2552, 1178, 120])
    }

    @Test func aSetHeightAndRateKeepTheScreensShape() throws {
        let defaults = try #require(UserDefaults(suiteName: "PcStreamTests.set"))
        defer { defaults.removePersistentDomain(forName: "PcStreamTests.set") }
        defaults.set(720, forKey: PcStream.heightKey)
        defaults.set(60, forKey: PcStream.fpsKey)
        let panel = PcStream.panel(defaults, screen: iphone15Pro)
        #expect([panel.width, panel.height, panel.fps] == [1560, 720, 60])
    }
}
