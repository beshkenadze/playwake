import SwiftUI

@main
struct PlaywakeApp: App {
    @StateObject private var session = SessionController()

    init() {
        if StateDirectory.current.migratesDocuments {
            StateDirectory.migrateDefaults()
        }
        // Covers load through URLSession.shared; keep them across scrolls and launches.
        URLCache.shared = URLCache(memoryCapacity: 64 << 20, diskCapacity: 256 << 20)
        #if targetEnvironment(macCatalyst)
        MacUpdater.start()
        #endif
    }

    var body: some Scene {
        WindowGroup {
            RootView(session: session)
                .preferredColorScheme(.dark)
        }
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button("Settings…") { session.open(.settings) }
                    .keyboardShortcut(",", modifiers: .command)
            }
            #if targetEnvironment(macCatalyst)
            CommandGroup(after: .appInfo) {
                Button("Check for Updates…") { MacUpdater.checkForUpdates() }
                    .disabled(!MacUpdater.isAvailable)
            }
            #endif
        }
    }
}
