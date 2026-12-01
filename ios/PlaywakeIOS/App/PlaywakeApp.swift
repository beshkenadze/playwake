import SwiftUI
import UIKit

@main
struct PlaywakeApp: App {
    @StateObject private var session = SessionController()
    #if targetEnvironment(macCatalyst)
    @UIApplicationDelegateAdaptor(StreamQuitMenu.self) private var quitMenu
    #endif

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
                #if targetEnvironment(macCatalyst)
                .onChange(of: session.streaming, initial: true) { _, _ in quitMenu.update(session) }
                #endif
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

#if targetEnvironment(macCatalyst)
/// Catalyst owns the Quit item. Replace that group while a stream is active;
/// when the stream ends UIKit builds its normal Quit item again.
@MainActor
private final class StreamQuitMenu: UIResponder, UIApplicationDelegate {
    private weak var session: SessionController?

    func update(_ session: SessionController) {
        self.session = session
        UIMenuSystem.main.setNeedsRebuild()
    }

    override func buildMenu(with builder: any UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == UIMenuSystem.main, session?.streaming == true else { return }
        let end = UIKeyCommand(title: "End Stream", action: #selector(endStream), input: "q", modifierFlags: .command)
        end.wantsPriorityOverSystemBehavior = true
        builder.replaceChildren(ofMenu: .quit) { _ in [end] }
    }

    @objc private func endStream() { session?.stop() }
}
#endif
