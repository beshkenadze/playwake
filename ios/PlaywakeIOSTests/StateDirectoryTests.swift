import Foundation
import Testing
@testable import Playwake

/// The app's state lives in Application Support, not in Documents.
struct StateDirectoryTests {
    private let support = URL(fileURLWithPath: "/Library/Application Support", isDirectory: true)
    private let temporary = URL(fileURLWithPath: "/tmp/run", isDirectory: true)

    private func resolve(_ arguments: [String]) -> StateDirectory {
        StateDirectory.resolve(arguments: arguments, applicationSupport: support, temporary: temporary,
                               bundleIdentifier: "io.example.app")
    }

    @Test func theStateIsInApplicationSupportUnderTheBundleIdAndTakesTheDocuments() {
        let state = resolve(["Playwake"])
        #expect(state.url.path == "/Library/Application Support/io.example.app")
        #expect(state.sessionFile.path == "/Library/Application Support/io.example.app/playwake-session.json")
        #expect(state.migratesDocuments)
    }

    @Test func aStateDirArgumentIsUsedAsIsAndTakesNothingFromDocuments() {
        #expect(resolve(["Playwake", "-stateDir", "check"])
            == StateDirectory(url: URL(fileURLWithPath: "/tmp/run/check"), migratesDocuments: false))
        #expect(resolve(["Playwake", "-stateDir", "/var/state"]).url.path == "/var/state")
        #expect(resolve(["Playwake", "-stateDir", ""]).migratesDocuments)
        #expect(resolve(["Playwake", "-stateDir"]).migratesDocuments)
    }

    @Test func theOldBundleIdsStateIsTakenOnlyWhenABuildLeftItThere() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("support-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let documents = URL(fileURLWithPath: "/Documents", isDirectory: true)
        let legacy = root.appendingPathComponent(StateDirectory.legacyBundleIdentifier, isDirectory: true)
        #expect(StateDirectory.migrationSource(applicationSupport: root, documents: documents) == documents)

        try FileManager.default.createDirectory(at: legacy, withIntermediateDirectories: true)
        #expect(StateDirectory.migrationSource(applicationSupport: root, documents: documents) == documents)

        FileManager.default.createFile(atPath: legacy.appendingPathComponent("playwake-session.migrated").path,
                                       contents: Data())
        #expect(StateDirectory.migrationSource(applicationSupport: root, documents: documents) == legacy)

        try FileManager.default.removeItem(at: legacy.appendingPathComponent("playwake-session.migrated"))
        FileManager.default.createFile(atPath: legacy.appendingPathComponent("playwake-session.json").path,
                                       contents: Data("{}".utf8))
        #expect(StateDirectory.migrationSource(applicationSupport: root, documents: documents) == legacy)

        // A launch that moved the session file and stopped before the rest.
        try FileManager.default.removeItem(at: legacy.appendingPathComponent("playwake-session.json"))
        FileManager.default.createFile(atPath: legacy.appendingPathComponent("playwake-session.pc.json").path,
                                       contents: Data("{}".utf8))
        #expect(StateDirectory.migrationSource(applicationSupport: root, documents: documents) == legacy)
    }

    @Test func theOldSettingsAreCopiedOnceWithoutOverwritingNewOnes() throws {
        let old = "old-\(UUID().uuidString)", new = "new-\(UUID().uuidString)"
        let previous = try #require(UserDefaults(suiteName: old))
        let defaults = try #require(UserDefaults(suiteName: new))
        defer {
            previous.removePersistentDomain(forName: old)
            defaults.removePersistentDomain(forName: new)
        }
        previous.set("off", forKey: "virtualPad")
        previous.set(3, forKey: "padStyle")
        defaults.set(5, forKey: "padStyle")
        // A launch argument or a registered default is not a saved setting.
        defaults.register(defaults: ["virtualPad": "auto"])

        StateDirectory.migrateDefaults(from: old, to: new, in: defaults)
        #expect(defaults.string(forKey: "virtualPad") == "off")
        #expect(defaults.integer(forKey: "padStyle") == 5)

        defaults.removeObject(forKey: "virtualPad")
        StateDirectory.migrateDefaults(from: old, to: new, in: defaults)
        #expect(defaults.persistentDomain(forName: new)?["virtualPad"] == nil)
    }

    @Test func thePreparedDirectoryIsPrivateAndOutOfBackups() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("state-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let state = StateDirectory(url: root.appendingPathComponent("io.example.app"), migratesDocuments: true)
        try state.prepare()
        try state.prepare()
        let attributes = try FileManager.default.attributesOfItem(atPath: state.url.path)
        #expect((attributes[.posixPermissions] as? NSNumber)?.intValue == 0o700)
        let values = try state.url.resourceValues(forKeys: [.isExcludedFromBackupKey])
        #expect(values.isExcludedFromBackup == true)
    }
}
