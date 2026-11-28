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
                       bundleIdentifier: Bundle.main.bundleIdentifier ?? "io.github.beshkenadze.playwake.ios")
    }

    /// Where older builds kept the state.
    static var documents: URL {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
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
