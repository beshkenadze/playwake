import Foundation

/// Where the sign-in, the paired PCs and the caches are kept:
/// `Application Support/<bundle id>`, out of the backups. Not Documents: on a
/// Mac that folder syncs to iCloud, which uploads the secrets and can take a
/// file off the disk. Debug builds take `-stateDir <path>` (relative to the
/// temporary directory), so a check can start empty without touching the
/// saved state.
struct StateDirectory: Equatable {
    let url: URL
    /// False for `-stateDir`: such a run must not take the state of older builds.
    let migratesDocuments: Bool

    static var current: StateDirectory {
        let files = FileManager.default
        return resolve(arguments: ProcessInfo.processInfo.arguments,
                       applicationSupport: files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0],
                       temporary: files.temporaryDirectory,
                       bundleIdentifier: Bundle.main.bundleIdentifier ?? "app.bshk.playwake")
    }

    /// The bundle id of builds before app.bshk.playwake.
    static let legacyBundleIdentifier = "io.github.beshkenadze.playwake.ios"

    /// Where older builds kept the state.
    static var migrationSource: URL {
        let files = FileManager.default
        return migrationSource(applicationSupport: files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0],
                               documents: files.urls(for: .documentDirectory, in: .userDomainMask)[0])
    }

    /// The directory of the old bundle id when a build under it kept its state
    /// there: on a Mac, Application Support is shared, so the new id can take
    /// it. Otherwise Documents, where builds before that kept the state.
    static func migrationSource(applicationSupport: URL, documents: URL) -> URL {
        let legacy = applicationSupport.appendingPathComponent(legacyBundleIdentifier, isDirectory: true)
        // Any state file, or the mark of a finished move: a launch can stop
        // after moving some of the files.
        let names = (try? FileManager.default.contentsOfDirectory(atPath: legacy.path)) ?? []
        return names.contains { $0.hasPrefix("playwake-session.") } ? legacy : documents
    }

    /// Copies the saved settings of the old bundle id that the domain `name`
    /// has not saved, once. Launch arguments and registered defaults are not
    /// saved settings, so only the saved domain is compared. Only a Mac app can
    /// read another app's settings; on iOS the old domain reads as empty.
    static func migrateDefaults(from old: String = legacyBundleIdentifier,
                                to name: String = Bundle.main.bundleIdentifier ?? "app.bshk.playwake",
                                in defaults: UserDefaults = .standard) {
        let done = "PlaywakeDefaultsMigratedFrom"
        var saved = defaults.persistentDomain(forName: name) ?? [:]
        guard old != name, saved[done] == nil else { return }
        saved.merge(defaults.persistentDomain(forName: old) ?? [:]) { kept, _ in kept }
        saved[done] = old
        defaults.setPersistentDomain(saved, forName: name)
    }

    static func resolve(arguments: [String], applicationSupport: URL, temporary: URL,
                        bundleIdentifier: String) -> StateDirectory {
        #if DEBUG
        if let i = arguments.firstIndex(of: "-stateDir"), i + 1 < arguments.count, !arguments[i + 1].isEmpty {
            return StateDirectory(url: URL(fileURLWithPath: arguments[i + 1], relativeTo: temporary).standardizedFileURL,
                                  migratesDocuments: false)
        }
        #endif
        // A Mac app outside the sandbox shares Application Support with every app.
        return StateDirectory(url: applicationSupport.appendingPathComponent(bundleIdentifier, isDirectory: true),
                              migratesDocuments: true)
    }

    /// Makes the directory, readable by this user only and left out of backups.
    /// The flag is on the directory: the core replaces its files on each save,
    /// which would drop a flag set on a file.
    func prepare() throws {
        let files = FileManager.default
        try files.createDirectory(at: url, withIntermediateDirectories: true)
        try files.setAttributes([.posixPermissions: 0o700], ofItemAtPath: url.path)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var url = url
        try url.setResourceValues(values)
    }

    var sessionFile: URL { url.appendingPathComponent("playwake-session.json") }
}
