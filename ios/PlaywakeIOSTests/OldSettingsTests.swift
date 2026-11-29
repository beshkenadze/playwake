import Foundation
import Testing
@testable import Playwake

/// The settings kept in UserDefaults move to the core once.
struct OldSettingsTests {
    private func defaults(_ name: String) throws -> UserDefaults {
        let defaults = try #require(UserDefaults(suiteName: "OldSettingsTests.\(name)"))
        defaults.removePersistentDomain(forName: "OldSettingsTests.\(name)")
        return defaults
    }

    /// The app's own state directory, which takes the old settings.
    private let real = StateDirectory.resolve(arguments: [], applicationSupport: URL(fileURLWithPath: "/a"),
                                              temporary: URL(fileURLWithPath: "/t"), bundleIdentifier: "b")

    private func object(_ text: String) -> [String: AnyHashable] {
        (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: AnyHashable] ?? [:]
    }

    @Test func theSavedKeysBecomeTheCoresFieldsAndOnlyThose() {
        // The core's test parses this same JSON (session_store.rs).
        let old = OldSettings.read(["streamHeight": 1440, "playoutMs": 150, "pcStreamHeight": 720, "pcStreamFps": 120,
                                    "pcStreamBitrate": 80, "pcStreamHdrOff": true, "showStats": true])
        #expect(old as? [String: AnyHashable] == ["xbox_height": 1440, "jitter_ms": 150, "pc_stream_height": 720,
                                                   "pc_fps": 120, "pc_bitrate_mbps": 80, "pc_hdr_off": true,
                                                   "stats": "detailed"])
        // The mode wins over the older switch; nothing saved is nothing moved.
        #expect(OldSettings.read(["statsMode": "compact", "showStats": true]) as? [String: AnyHashable] == ["stats": "compact"])
        #expect(OldSettings.read(["showStats": false]) as? [String: AnyHashable] == ["stats": "off"])
        #expect(OldSettings.read([:]).isEmpty)
    }

    @Test func theKeysGoOnlyOnceTheCoreSavedThemAndOnlyOnce() throws {
        let name = "OldSettingsTests.move"
        let defaults = try defaults("move")
        defaults.set(1440, forKey: "streamHeight")
        defaults.set(5, forKey: "playoutMs")
        defaults.set(true, forKey: "vsyncOn")

        var handed: [String] = []
        #expect(!OldSettings.move(defaults, domain: name, state: real) { handed.append($0); return -1 })
        #expect(defaults.integer(forKey: "streamHeight") == 1440, "a failed save keeps the keys")

        #expect(OldSettings.move(defaults, domain: name, state: real) { handed.append($0); return 0 })
        #expect(handed.count == 2 && object(handed[1]) == ["xbox_height": 1440, "jitter_ms": 5])
        #expect(defaults.object(forKey: "streamHeight") == nil && defaults.object(forKey: "playoutMs") == nil)
        #expect(defaults.bool(forKey: "vsyncOn"), "V-Sync stays the app's own")

        #expect(OldSettings.move(defaults, domain: name, state: real) { handed.append($0); return 0 })
        #expect(handed.count == 2, "a second launch hands nothing")
    }

    /// A `-stateDir` run, whose state is thrown away, takes nothing.
    @Test func aThrowawayStateTakesNoSettings() throws {
        let name = "OldSettingsTests.throwaway"
        let defaults = try defaults("throwaway")
        defaults.set(1440, forKey: "streamHeight")
        let throwaway = StateDirectory.resolve(arguments: ["-stateDir", "check"], applicationSupport: URL(fileURLWithPath: "/a"),
                                               temporary: URL(fileURLWithPath: "/t"), bundleIdentifier: "b")
        #expect(!throwaway.migratesDocuments)
        var handed = 0
        #expect(OldSettings.move(defaults, domain: name, state: throwaway) { _ in handed += 1; return 0 })
        #expect(handed == 0 && defaults.integer(forKey: "streamHeight") == 1440)
    }

    /// A value saved in the core after a failed move outlives the old copy.
    @Test func aNewerValueForgetsItsOldCopyOnly() throws {
        let name = "OldSettingsTests.forget"
        let defaults = try defaults("forget")
        defaults.set(720, forKey: "streamHeight")
        defaults.set(50, forKey: "playoutMs")
        OldSettings.forget("height", in: defaults)
        #expect(OldSettings.read(defaults.persistentDomain(forName: name) ?? [:]) as? [String: AnyHashable]
                == ["jitter_ms": 50])
        // Every old key has a core field that forgets it.
        let forgotten = ["height", "jitter_ms", "stats", "pc_stream_height", "pc_fps", "pc_bitrate", "pc_hdr"]
            .flatMap(OldSettings.keys(of:))
        #expect(Set(forgotten) == Set(OldSettings.keys))
    }

    /// The lab scripts' `-streamHeight` overrides the saved height, if offered.
    @Test func aLaunchHeightMustBeOffered() {
        #expect(SessionController.launchHeight(["streamHeight": "1440"]) == 1440)
        #expect(SessionController.launchHeight(["streamHeight": "900"]) == nil)
        #expect(SessionController.launchHeight([:]) == nil)
    }
}
