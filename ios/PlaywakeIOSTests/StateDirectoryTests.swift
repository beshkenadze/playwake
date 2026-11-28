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
