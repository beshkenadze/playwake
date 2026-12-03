import Foundation
import SwiftUI
import UIKit

struct DeviceCode {
    let url: URL?
    let code: String
    let prefilled: Bool
}

@MainActor
final class SessionController: ObservableObject {
    /// The Microsoft account, which only the Xbox sections need.
    enum Account: Equatable {
        case restoring
        case signedOut
        case signingIn
        case signedIn
    }

    /// What shows when no stream and no sign-in code is up.
    enum Screen: Equatable {
        case splash
        case welcome
        case home
    }

    enum Target: Equatable {
        case home
        case cloud
    }

    /// What the last stream played, for Reconnect.
    enum StreamTarget: Equatable {
        case console(XboxConsole)
        case game(CloudGame)
        case pc(PcGame)
    }

    /// A PC refused to start `game` because it runs `other`: ask the user
    /// whether to end it.
    struct PcReplace: Equatable {
        let game: PcGame
        let other: PcOtherApp
    }

    /// The PIN to enter in Sunshine on a PC being paired.
    struct Pairing: Equatable {
        let name: String
        let pin: String
    }

    /// Home navigation: tabs on iPhone, sidebar on iPad and Mac.
    enum Section: Hashable, CaseIterable {
        case consoles, cloud, pcs, settings
    }

    /// In the order the menu shows them.
    /// The core's stream menu items; the raw values are its codes.
    enum MenuItem: UInt32, CaseIterable {
        case resume, guide, statistics, mouse, touch, keyboard, controls, reconnect, end

        /// The rows shown, in the core's order: Touch and Keyboard only while
        /// the stream takes touches, the on-screen pad's editor only with
        /// Playwake's pad.
        static func shown(touches: Bool, customPad: Bool = false, pc: Bool = false) -> [MenuItem] {
            let offers = pw_menu_offers(pc: pc, statistics: true, mouse: true, touch: touches, controls: customPad)
            var codes = [UInt32](repeating: 0, count: allCases.count)
            let count = pw_stream_menu(offers, &codes, codes.count)
            return codes.prefix(count).compactMap(MenuItem.init(rawValue:))
        }

        /// The core's title; a row adds the state it shows.
        func title(pc: Bool) -> String {
            guard let raw = pw_stream_menu_title(rawValue, pc) else { return "" }
            defer { pw_free_string(raw) }
            return String(cString: raw)
        }
    }

    @Published private(set) var account: Account = .restoring
    @Published private(set) var screen: Screen = .splash
    /// Why Xbox is not available: a saved sign-in that could not be read or
    /// refreshed, or a failed sign-in. Shown on the Xbox sections only.
    @Published private(set) var xboxError = ""
    /// A sign-in was tried in this launch, so the welcome shows why it failed.
    @Published private(set) var signInTried = false
    @Published private(set) var device: DeviceCode?
    @Published private(set) var consoles: [XboxConsole] = []
    @Published private(set) var cloud: [CloudGame] = []
    @Published private(set) var pcs: [PcComputer] = []
    @Published private(set) var pcGames: [PcGame] = []
    @Published private(set) var pcLoading = true
    @Published private(set) var pairing: Pairing?
    @Published private(set) var pcReplace: PcReplace?
    @Published private(set) var status = ""
    /// What the PCs are doing or why they failed, for the PC section.
    @Published private(set) var pcStatus = ""
    @Published private(set) var streaming = false {
        didSet { Gamepad.monitorBackground(streaming) }
    }
    @Published private(set) var stats = LabStats()
    /// What the statistics overlay shows, the same for a PC and an Xbox stream.
    @Published private(set) var overlay = StatsOverlay()
    @Published var target: Target = .home
    @Published var section: Section = .consoles
    /// The preferences every client shares; `setPreference` changes them.
    @Published private(set) var prefs: PlaywakeCore.Preferences
    /// The Xbox stream's height; a `-streamHeight <height>` launch, as the
    /// lab scripts start, overrides the saved one without saving it.
    var height: UInt32 {
        get { heightOverride ?? prefs.height }
        set { setPreference("height", newValue) }
    }
    private let heightOverride = SessionController.launchHeight(UserDefaults.standard
        .volatileDomain(forName: UserDefaults.argumentDomain))

    nonisolated static func launchHeight(_ arguments: [String: Any]) -> UInt32? {
        (arguments["streamHeight"] as? String).flatMap(UInt32.init)
            .flatMap { PlaywakeCore.choices.xboxHeights.contains($0) ? $0 : nil }
    }
    @Published var statsMode: StatsMode {
        didSet { if !fixture, statsMode != prefs.stats { setPreference("stats", statsMode.rawValue) } }
    }
    @Published private(set) var streamTitle = ""
    /// The stream is from a PC: taps and the pointer over the video go to it.
    @Published private(set) var pcStream = false
    /// False until the first decoded frame; the connecting screen covers the video.
    @Published private(set) var firstFrame = false
    @Published private(set) var menuOpen = false
    /// The on-screen pad's editor is over the open menu.
    @Published var editingPad = false
    @Published var menuSelection = 0
    /// Smoothing, the core's jitter buffer: Xbox video waits this long for late packets.
    var playoutMs: Int { prefs.jitterMs }
    @Published var vsyncOn: Bool
    /// The core's preference; a change applies to the next stream.
    @Published var audioVideoSync = PlaywakeCore.shared.audioVideoSync
    /// The core's shared preference; a change applies to the next stream.
    @Published var smoothestPacing = PlaywakeCore.shared.smoothestPacing
    private(set) var interpolationBackend: VideoFrameInterpolation.Backend?

    let renderer = LowLatencyVideoRenderer()
    private let core = PlaywakeCore.shared
    private var pcStatsTask: Task<Void, Never>?
    private let autoStream = ProcessInfo.processInfo.arguments.contains("-autostream")
    private var autoStarted = false
    private var rtc: XboxRTC?
    private var pcPlayer: PcPlayer?
    private var autoAdded = false
    private var streamStart: DispatchTime?
    private var restoreAsked = false
    private var lastTarget: StreamTarget?
    private var fixture = false
    /// A fixture's PCs stay: the network's do not replace them.
    private var fixturePcs = false
    private var pairedPc = false
    /// `pcStatus` says what is asked of the PCs until the next `pcs` answers.
    private var changingPcs = false
    private var opensSection = false
    private var streamStartedAt: CFAbsoluteTime = 0
    /// A PC stream that broke off starts again by the core's rule: the tries
    /// made, when the stream showed its first frame, and the waiting try.
    private var retries: UInt32 = 0
    private var videoAt: TimeInterval?
    private var retryTask: Task<Void, Never>?
    /// A try waits to start a broken PC stream again.
    var retryWaits: Bool { retryTask != nil }

    init() {
        let defaults = UserDefaults.standard
        let prefs = PlaywakeCore.shared.preferences
        self.prefs = prefs
        statsMode = prefs.stats
        vsyncOn = defaults.object(forKey: "vsyncOn") == nil
            ? true : defaults.bool(forKey: "vsyncOn")
        core.onEvent = { [weak self] event in
            self?.handle(event)
        }
        // Read before the catalog's thread can rewrite the saved PCs.
        pairedPc = core.hasPairedPc
        core.pcCatalog()
        #if DEBUG
        let arguments = ProcessInfo.processInfo.arguments
        if let i = arguments.firstIndex(of: "-uiFixture"), i + 1 < arguments.count {
            loadFixture(arguments[i + 1])
        }
        // `-section cloud`: opens a section with live data.
        if let i = arguments.firstIndex(of: "-section"), i + 1 < arguments.count,
           let opened = Section.allCases.first(where: { "\($0)" == arguments[i + 1] }) {
            section = opened
            opensSection = true
        }
        // `-pcPair` and `-pcPlay` work on the PC section.
        if !opensSection, arguments.contains("-pcPair") || arguments.contains("-pcPlay") {
            section = .pcs
            opensSection = true
        }
        #endif
        if !fixture {
            showStart()
        }
    }

    /// The first screen: home once signed in, with a paired PC or a section
    /// asked for; the welcome when neither; the splash while the saved
    /// sign-in is read and nothing else decides.
    nonisolated static func startScreen(account: Account, pairedPc: Bool, opensSection: Bool) -> Screen {
        if account == .signedIn || pairedPc || opensSection { return .home }
        return account == .restoring ? .splash : .welcome
    }

    /// The account after a core `error` came while it was `account`, and
    /// whether the message says why Xbox is unavailable rather than being a
    /// status. A saved sign-in that cannot be read or refreshed leaves the
    /// account signed out, so it keeps no one from the PCs.
    nonisolated static func afterError(_ account: Account, codeShown: Bool) -> (account: Account, xbox: Bool) {
        switch account {
        case .restoring: (.signedOut, true)
        // With the code up, `done` ends the sign-in.
        case .signingIn: (codeShown ? .signingIn : .signedOut, true)
        case .signedOut, .signedIn: (account, false)
        }
    }

    /// A PC stream ends with `pcEnded`; an Xbox error, such as a late
    /// restore, leaves it alone.
    nonisolated static func errorEndsStream(streaming: Bool, pcStream: Bool) -> Bool {
        streaming && !pcStream
    }

    /// The Settings row for the Microsoft account.
    nonisolated static func accountSummary(_ account: Account, consoles: Int) -> String {
        switch account {
        case .signedIn: consoles == 1 ? "1 console" : "\(consoles) consoles"
        case .restoring, .signingIn: "Signing in…"
        case .signedOut: "Not signed in"
        }
    }

    /// The console `id` as it is now, if it can be started: a console that
    /// went offline cannot, one that came on can.
    nonisolated static func playable(_ consoles: [XboxConsole], id: String) -> XboxConsole? {
        consoles.first { $0.id == id && ConsolePower($0.power) != .offline }
    }

    /// The section home opens on: the PCs without a Microsoft account.
    nonisolated static func startSection(account: Account, asked: Section?) -> Section {
        asked ?? (account == .signedIn ? .consoles : .pcs)
    }

    /// Leaves the splash or the welcome once the account is known; home stays.
    private func showStart() {
        guard screen != .home else { return }
        screen = Self.startScreen(account: account, pairedPc: pairedPc, opensSection: opensSection)
        if screen == .home {
            section = Self.startSection(account: account, asked: opensSection ? section : nil)
        }
    }

    /// The welcome's way to the PCs, without a Microsoft account.
    func openPcs() {
        open(.pcs)
    }

    /// Opens home on `section`, as the menu's Settings does from the splash
    /// or the welcome.
    func open(_ section: Section) {
        self.section = section
        screen = .home
    }

    func refreshPcs() {
        pcLoading = true
        core.pcCatalog()
    }

    /// Adds a PC by its address, for one the network search does not find.
    func addPc(address: String) {
        let address = address.trimmingCharacters(in: .whitespaces)
        guard !address.isEmpty else { return }
        pcLoading = true
        changingPcs = true
        pcStatus = "Looking for Sunshine at \(address)…"
        core.addPc(address: address)
    }

    func editPc(_ computer: PcComputer, name: String, address: String) -> String? {
        if let error = core.editPc(id: computer.id, name: name, address: address) { return error }
        refreshPcs()
        return nil
    }

    func forgetPc(_ computer: PcComputer) -> String? {
        if let error = core.forgetPc(id: computer.id) { return error }
        pcs.removeAll { $0.id == computer.id }
        pcGames.removeAll { $0.pc == computer.id }
        pairedPc = core.hasPairedPc
        refreshPcs()
        return nil
    }

    /// Ends `game` on its PC; the library follows once the PC answers.
    func quitPc(_ game: PcGame) {
        changingPcs = true
        pcStatus = "Quitting \(game.name)…"
        #if DEBUG
        if fixturePcs {
            // The PC ended it at once.
            pcGames = pcGames.map { var ended = $0; if ended.id == game.id { ended.shelf = .all }; return ended }
            changingPcs = false
            pcStatus = ""
            return
        }
        #endif
        core.quitPc(game: game.id)
    }

    /// Pairs with an unpaired PC; `pairing` shows the PIN meanwhile.
    func pair(_ computer: PcComputer) {
        guard let address = computer.address else { return }
        pcStatus = "Pairing with \(computer.name)…"
        core.pairPc(address: address)
    }

    /// `endOther`: the app the user agreed to end on the PC, for this start
    /// only; Reconnect never ends one.
    /// `retry`: the core's rule starts the stream again; the user's own start
    /// gives it its tries anew.
    func startPc(_ game: PcGame, endOther: UInt32 = 0, retry: Bool = false) {
        if !retry { retries = 0 }
        let backend = prefs.interpolationBackend
        beginStreaming(.pc(game), title: game.name, status: "Starting \(game.name) on the PC…",
                       interpolation: backend)
        let player = PcPlayer(renderer: renderer)
        player.onFirstFrame = { [weak self] in
            self?.firstFrame = true
            self?.videoAt = ProcessInfo.processInfo.systemUptime
        }
        player.onMenu = { [weak self] events in self?.handleMenu(events) }
        pcPlayer = player
        let screen = PcStream.screen
        LabLog.write("pc: screen \(screen.width)x\(screen.height)@\(screen.fps) hdr \(screen.hdr), hevc \(PcStream.decodesHevc)")
        let options = PcStream.options(prefs, screen: screen, interpolation: backend)
        renderer.setStreamFps(Double(PcStream.panel(options).fps))
        // A refused start says why in `pcError`; leave the connecting screen.
        if !player.start(game: game.id, options: options, endOther: endOther) {
            stop()
            return
        }
        pcStatsTask = Task { [weak self] in
            var logged = pw_stream_stats()
            var ticks = 0
            await Self.repeating(every: .seconds(1)) {
                guard let self else { return false }
                guard let raw = self.pcPlayer?.stats() else { return true }
                let stats = self.renderer.withOutputScaling(raw)
                self.overlay = StatsOverlay(stats, core: self.core)
                ticks += 1
                // Every 5 s, so the log shows where the sound and the picture stumble.
                if ticks % 5 == 0 {
                    let speaker = self.pcPlayer?.speaker() ?? (starved: 0, fewestAheadMs: 0)
                    LabLog.write("pc 5s: \(self.core.statsLog(stats, since: logged)) | speaker starved +\(speaker.starved) "
                                 + String(format: "fewest %.1f ms ahead", speaker.fewestAheadMs))
                    logged = stats
                }
                return true
            }
        }
    }

    /// Calls `tick` every `interval` while it returns true. A cancel during
    /// the wait ends it before the next tick, so a stopped stream's task never
    /// reads the next stream.
    static func repeating(every interval: Duration, _ tick: () -> Bool) async {
        while (try? await Task.sleep(for: interval)) != nil, !Task.isCancelled, tick() {}
    }

    /// The PC ends the other app and starts the game the user asked for.
    /// Takes what the alert showed: dismissing it may clear `pcReplace` first.
    func confirmReplace(_ replace: PcReplace) {
        pcReplace = nil
        startPc(replace.game, endOther: replace.other.app)
    }

    func cancelReplace() {
        pcReplace = nil
    }

    /// The PC game to start again after its stream ended with `error`, by the
    /// core's rule; nil for an Xbox stream or an end without an error.
    nonisolated static func retried(after error: String?, target: StreamTarget?, hadVideo: Bool, retries: UInt32,
                                    asks: Bool) -> PcGame? {
        guard error != nil, case .pc(let game) = target,
              pw_pc_tries_again(hadVideo, retries, asks) else { return nil }
        return game
    }

    nonisolated static func retryStatus(_ attempt: UInt32) -> String {
        guard let raw = pw_pc_retry_status(attempt) else { return "" }
        defer { pw_free_string(raw) }
        return String(cString: raw)
    }

    /// What to ask after a PC stream ended: whether to end the other app the
    /// PC runs, when it refused to end it for `target` without consent.
    nonisolated static func replaceAsked(after target: StreamTarget?, other: PcOtherApp?) -> PcReplace? {
        guard let other, case .pc(let game) = target else { return nil }
        return PcReplace(game: game, other: other)
    }

    func refreshConsoles() {
        status = "Loading consoles…"
        core.consoles()
        core.cloudCatalog()
    }

    /// Field trials are read once per process, so a new cushion applies after
    /// the app is relaunched; stop the stream so the change is not mistaken
    /// for a live tweak.
    func setPlayoutMs(_ value: Int) {
        guard setPreference("jitter_ms", value) else {
            status = "Smoothing could not be saved"
            return
        }
        if streaming {
            stop()
            status = "Smoothing \(playoutMs) ms saved — relaunch Playwake to apply"
        }
    }

    /// Saves a preference by the core's JSON key; the core keeps it within
    /// what the settings offer, and a new value applies to the next stream.
    @discardableResult
    func setPreference(_ key: String, _ value: Any) -> Bool {
        setPreferences([key: value])
    }

    func setInterpolationMode(_ mode: FrameInterpolationMode) {
        var patch: [String: Any] = ["frame_interpolation": mode == .videoToolbox, "lsfg_enabled": mode.usesLSFG]
        if mode.usesLSFG { patch["lsfg_performance"] = mode == .lsfgPerformance }
        setPreferences(patch)
    }

    @discardableResult
    private func setPreferences(_ patch: [String: Any]) -> Bool {
        // Settings a failed first move left in UserDefaults go first; if they
        // still cannot move, this one's old copy goes, so a later move cannot
        // put it over the new value.
        let takesOld = !fixture
        let moved = takesOld && OldSettings.move()
        let saved = core.updatePreferences(patch)
        if saved, takesOld, !moved { for key in patch.keys { OldSettings.forget(key) } }
        if !saved { LabLog.write("settings: \(patch.keys.sorted().joined(separator: ", ")) not saved") }
        prefs = core.preferences
        return saved
    }

    func setStreamShortcut(_ action: Int, _ shortcut: PlaywakeCore.Shortcut?) {
        guard pw_set_stream_shortcut(UInt32(action), shortcut?.code ?? 0, shortcut?.shift ?? false) == 0 else {
            LabLog.write("settings: stream shortcut not saved")
            return
        }
        prefs = core.preferences
    }

    /// A binding to the preference at `path`, saved under the core's `key`.
    func preference<Value>(_ path: KeyPath<PlaywakeCore.Preferences, Value>, _ key: String) -> Binding<Value> {
        Binding(get: { self.prefs[keyPath: path] }, set: { self.setPreference(key, $0) })
    }

    /// The Xbox bitrate `steps` steps up or down; `wraps` goes from the
    /// highest to the lowest.
    func stepXboxBitrate(_ steps: Int, wraps: Bool = false) {
        let current = prefs.bitrateMbps
        var next = PlaywakeCore.nextXboxBitrate(current, steps: steps)
        if wraps, next == current { next = PlaywakeCore.nextXboxBitrate(current, steps: -Int(UInt16.max)) }
        setPreference("bitrate_mbps", next)
    }

    /// The PC bitrate `steps` steps up or down, Auto below the lowest.
    func stepPcBitrate(_ steps: Int, wraps: Bool = false) {
        let current = prefs.pcBitrateMbps
        var next = PlaywakeCore.nextPcBitrate(current, steps: steps)
        if wraps, next == current { next = 0 }
        setPreference("pc_bitrate", next)
    }

    /// Applies live: CAMetalLayer.displaySyncEnabled can change mid-stream.
    func setAudioVideoSync(_ on: Bool) {
        core.audioVideoSync = on
        audioVideoSync = core.audioVideoSync
    }

    func setSmoothestPacing(_ on: Bool) {
        core.smoothestPacing = on
        smoothestPacing = core.smoothestPacing
    }

    func setVsync(_ on: Bool) {
        vsyncOn = on
        UserDefaults.standard.set(on, forKey: "vsyncOn")
        renderer.setDisplaySync(on)
    }

    func restore() {
        guard account == .restoring, !restoreAsked, !fixture else { return }
        restoreAsked = true
        core.restore()
    }

    func signIn() {
        account = .signingIn
        signInTried = true
        xboxError = ""
        status = "Contacting Microsoft…"
        core.signIn()
    }

    func cancelSignIn() {
        core.cancelSignIn()
        device = nil
        account = .signedOut
        status = ""
    }

    func signOut() {
        stop()
        core.signOut()
    }

    func startHome(_ console: XboxConsole) {
        // By id: a refresh may have changed the console's power state.
        guard let index = consoles.firstIndex(where: { $0.id == console.id }) else {
            status = "\(console.name) is no longer on this account"
            return
        }
        let backend = xboxInterpolationBackend
        beginStreaming(.console(console), title: console.name.isEmpty ? console.model : console.name,
                       interpolation: backend)
        core.streamHome(console: index, height: backend?.usesNativeSize == false ? VideoFrameInterpolation.sourceHeight : height)
    }

    func startCloud(_ game: CloudGame) {
        let backend = xboxInterpolationBackend
        beginStreaming(.game(game), title: game.name, interpolation: backend)
        core.streamCloud(game: game.id, height: backend?.usesNativeSize == false ? VideoFrameInterpolation.sourceHeight : height)
    }

    private var xboxInterpolationBackend: VideoFrameInterpolation.Backend? {
        guard let backend = prefs.interpolationBackend else { return nil }
        #if targetEnvironment(macCatalyst)
        let displayHz = MacDisplayClock.maximumFramesPerSecond ?? Double(PcStream.screen.fps)
        #else
        let displayHz = Double(PcStream.screen.fps)
        #endif
        return pw_interpolation_refresh_supported(pw_xbox_fps(), displayHz) ? backend : nil
    }

    func stop() {
        // Leaving the stream leaves a waiting try too, and its status.
        if let waiting = retryTask {
            waiting.cancel()
            retryTask = nil
            pcStatus = ""
        }
        rtc?.stop()
        rtc = nil
        pcPlayer?.stop()
        pcPlayer = nil
        pcStatsTask?.cancel()
        pcStatsTask = nil
        core.stop()
        streaming = false
        firstFrame = false
        menuOpen = false
        editingPad = false
        UIApplication.shared.isIdleTimerDisabled = false
    }

    func reconnect() {
        guard let target = lastTarget else { return }
        stop()
        switch target {
        case .console(let console): startHome(console)
        case .game(let game): startCloud(game)
        case .pc(let game): startPc(game)
        }
    }

    // MARK: - Stream menu

    func openMenu() {
        if let pcPlayer { pcPlayer.openMenu() } else if let rtc { rtc.openMenu() } else if fixture { handleMenu(UInt32(PW_ROUTE_MENU_OPENED)) }
    }

    func closeMenu(guide: Bool = false) {
        if let pcPlayer { pcPlayer.closeMenu(guide: guide) } else if let rtc { rtc.closeMenu(guide: guide) } else if fixture { handleMenu(UInt32(PW_ROUTE_MENU_CLOSED)) }
    }

    /// Fingers on the video go to the stream, not to the menu: a PC stream
    /// on a touch screen.
    var streamTakesTouches: Bool { pcStream && TouchInput.supported }

    var menuItems: [MenuItem] {
        MenuItem.shown(touches: streamTakesTouches,
                       customPad: VirtualPad.editable(style: .stored(), mode: .stored()), pc: pcStream)
    }

    /// The game a pad layout of its own is kept for: a home console's stream
    /// is named after the console, whatever it plays, so it has none.
    var padGame: String? { Self.padGame(target: lastTarget, title: streamTitle) }

    nonisolated static func padGame(target: StreamTarget?, title: String) -> String? {
        if case .console = target { return nil }
        return title.isEmpty ? nil : title
    }

    func perform(_ item: MenuItem) {
        switch item {
        case .resume: closeMenu()
        case .guide: closeMenu(guide: true)
        case .statistics: statsMode = statsMode.next
        case .mouse: KeyboardMouse.shared.toggleMode()
        case .touch: TouchInput.shared.toggleMode()
        case .keyboard:
            SoftKeyboard.shared.show()
            closeMenu()
        case .controls: editingPad = true
        case .reconnect: reconnect()
        case .end: stop()
        }
    }

    func performShortcut(_ action: Int) {
        guard streaming, !editingPad,
              let shortcut = PlaywakeCore.ShortcutAction(rawValue: action),
              pw_stream_shortcut_available(UInt32(action), firstFrame) else { return }
        switch shortcut {
        case .menu: menuOpen ? closeMenu() : openMenu()
        case .end: perform(.end)
        case .reconnect: perform(.reconnect)
        case .statistics: perform(.statistics)
        case .guide: perform(.guide)
        }
    }

    enum Chord { case quit, stats }

    /// Moonlight's chord in route `events`, whether the menu is open or not;
    /// none while the pad editor is open, which would lose its unsaved layout.
    nonisolated static func chord(after events: UInt32, editingPad: Bool) -> Chord? {
        guard !editingPad else { return nil }
        if events & UInt32(PW_ROUTE_QUIT) != 0 { return .quit }
        if events & UInt32(PW_ROUTE_STATS) != 0 { return .stats }
        return nil
    }

    /// Whether the pad editor stays over the menu after route `events`:
    /// controller keys do not move the menu under it, Back closes it, and it
    /// goes with the menu.
    static func editorStays(after events: UInt32, menuOpen: Bool) -> Bool {
        menuOpen && events & UInt32(PW_ROUTE_KEY_BACK) == 0
    }

    private func handleMenu(_ events: UInt32) {
        switch Self.chord(after: events, editingPad: editingPad) {
        case .quit:
            stop()
            return
        case .stats: statsMode = statsMode.next
        case nil: break
        }
        if events & UInt32(PW_ROUTE_MENU_OPENED) != 0 {
            menuOpen = true
            menuSelection = 0
        }
        if events & UInt32(PW_ROUTE_MENU_CLOSED) != 0 {
            menuOpen = false
        }
        if editingPad {
            editingPad = Self.editorStays(after: events, menuOpen: menuOpen)
            return
        }
        let items = menuItems
        let count = items.count
        if events & UInt32(PW_ROUTE_KEY_PREVIOUS) != 0 {
            menuSelection = (menuSelection + count - 1) % count
        }
        if events & UInt32(PW_ROUTE_KEY_NEXT) != 0 {
            menuSelection = (menuSelection + 1) % count
        }
        if events & UInt32(PW_ROUTE_KEY_ACTIVATE) != 0 {
            perform(items[menuSelection])
        }
        if events & UInt32(PW_ROUTE_KEY_BACK) != 0 {
            closeMenu()
        }
    }

    private func beginStreaming(_ target: StreamTarget, title: String, status: String = "Starting the Xbox session…",
                                interpolation: VideoFrameInterpolation.Backend? = nil) {
        // A stream the user starts while a try waits replaces the try.
        retryTask?.cancel()
        retryTask = nil
        lastTarget = target
        interpolationBackend = interpolation
        if case .pc = target { pcStream = true } else { pcStream = false }
        streamTitle = title
        firstFrame = false
        menuOpen = false
        editingPad = false
        streaming = true
        streamStart = .now()
        streamStartedAt = CFAbsoluteTimeGetCurrent()
        stats = LabStats()
        overlay = StatsOverlay()
        self.status = status
        UIApplication.shared.isIdleTimerDisabled = true
    }

    func handle(_ event: CoreEvent) {
        switch event {
        case .device(let url, let code, let prefilled):
            device = DeviceCode(url: url, code: code, prefilled: prefilled)
            status = "Enter the code at \(url?.host ?? "microsoft.com/link")"
        case .account:
            account = .signedIn
            xboxError = ""
            device = nil
            if screen != .home { section = .consoles }
            screen = .home
            status = "Loading consoles…"
            core.consoles()
            core.cloudCatalog()
        case .signedOut:
            account = .signedOut
            consoles = []
            cloud = []
            status = ""
            showStart()
        case .error(let message):
            let (next, xbox) = Self.afterError(account, codeShown: device != nil)
            account = next
            if xbox { xboxError = message } else { status = message }
            showStart()
            if Self.errorEndsStream(streaming: streaming, pcStream: pcStream) {
                stop()
            }
        case .consoles(let list):
            consoles = list
            status = list.isEmpty ? "No consoles found on this account" : ""
            if autoStream, !autoStarted, !streaming, let console = list.first {
                autoStarted = true
                startHome(console)
            }
        case .cloud(let games, _):
            // The Rust core emits a cached list first, then the fresh one.
            cloud = games
        case .status(let message):
            status = message
        case .ready(let stun, _, let session, let bitrateKbps):
            startMedia(stun: stun.first, session: session, bitrateKbps: bitrateKbps)
        case .done:
            device = nil
            if account == .signingIn {
                account = .signedOut
            }
        case .pcs(let computers, let games):
            #if DEBUG
            if fixturePcs { return }
            #endif
            pcs = computers
            pcGames = games
            pcLoading = false
            if changingPcs {
                changingPcs = false
                pcStatus = ""
            }
            #if DEBUG
            autoPc()
            #endif
        case .pcPin(let pin, let name):
            pairing = Pairing(name: name, pin: pin)
            pcStatus = "Enter \(pin) in Sunshine on \(name)"
            LabLog.write("pc: pairing PIN \(pin) for \(name)")
        case .pcPaired(let name):
            pairing = nil
            pcStatus = "Paired with \(name)"
            refreshPcs()
        case .pcStreaming(let session, let hevc, let hdr):
            guard session == pcPlayer?.session else { break }
            status = "Streaming \(hevc ? "HEVC" : "H.264")\(hdr ? " HDR" : "")"
            LabLog.write("pc: \(status), host touch \(pw_input_host_supports_touch())")
        case .pcHdr(let session, let hdr, let mastering, _):
            // The player took it on the stream's thread already (`PcPlayer.hostSaid`).
            guard session == pcPlayer?.session else { break }
            LabLog.write("pc: host sends \(hdr ? "HDR" : "SDR")\(mastering == nil ? "" : " with its display's metadata")")
        case .pcEnded(let session, let error, let other):
            LabLog.write("pc: stream ended \(error ?? "")\(other.map { " (runs app \($0.app) \($0.name))" } ?? "")")
            // A stream that was replaced or stopped already is not this one.
            if session == pcPlayer?.session, streaming {
                let hadVideo = firstFrame
                if let at = videoAt, ProcessInfo.processInfo.systemUptime - at >= Double(pw_pc_retry_stable_ms()) / 1000 {
                    retries = 0
                }
                videoAt = nil
                stop()
                let asked = Self.replaceAsked(after: lastTarget, other: other)
                if let game = Self.retried(after: error, target: lastTarget, hadVideo: hadVideo, retries: retries,
                                           asks: asked != nil) {
                    retries += 1
                    LabLog.write("pc: try \(retries) after \(error ?? "")")
                    pcStatus = Self.retryStatus(retries)
                    retryTask = Task { [weak self] in
                        try? await Task.sleep(for: .milliseconds(Int(pw_pc_retry_pause_ms())))
                        guard !Task.isCancelled, let self else { return }
                        self.retryTask = nil
                        // Never ends another app: the user agreed to that once, for the first start.
                        self.startPc(game, retry: true)
                    }
                    return
                }
                retries = 0
                pcReplace = asked
                pcStatus = pcReplace == nil ? error ?? "" : ""
            }
        case .pcError(let message):
            pairing = nil
            pcLoading = false
            changingPcs = false
            pcStatus = message
            LabLog.write("pc: \(message)")
        }
    }

    private func startMedia(stun: String?, session: UInt64, bitrateKbps: UInt32) {
        guard streaming else { return }
        renderer.setStreamFps(Double(pw_xbox_fps()))
        let rtc = XboxRTC(renderer: renderer)
        rtc.onStats = { [weak self] stats in
            guard let self else { return }
            self.stats = stats
            self.overlay = StatsOverlay(self.renderer.withOutputScaling(stats.streamStats), core: self.core)
            // The renderer outlives sessions, so its last frame must be from this one.
            if !self.firstFrame, stats.decodeFps > 0 || self.renderer.lastFrameAt > self.streamStartedAt {
                self.firstFrame = true
            }
            LabLog.write("stats \(stats.summary.replacingOccurrences(of: "\n", with: " | "))")
            SessionEvents.shared.publish(stats)
        }
        rtc.onEvent = { [weak self] event in
            guard let self else { return }
            switch event {
            case .state(let message):
                self.status = message
                LabLog.write("rtc: \(message)")
            case .inputReady:
                if let start = self.streamStart {
                    let ms = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1_000_000
                    LabLog.write(String(format: "input ready after %.0f ms", ms))
                }
            case .inputSent:
                break
            case .menu(let events):
                self.handleMenu(events)
            }
        }
        self.rtc = rtc
        Gamepad.shared.start()
        let dimensions = PlaywakeCore.xboxDimensions(height: height)
        rtc.start(.init(stun: stun, session: session, bitrateKbps: bitrateKbps,
                        width: dimensions.width, height: dimensions.height))
    }

    #if DEBUG
    /// `-pcPair <address>` pairs with that PC; `-pcPlay <name>` starts the
    /// first app whose name has it, for checks without touch or pointer.
    private func autoPc() {
        let arguments = ProcessInfo.processInfo.arguments
        func value(_ flag: String) -> String? {
            arguments.firstIndex(of: flag).flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
        }
        if let address = value("-pcPair"), pairing == nil {
            if let computer = pcs.first(where: { $0.address == address && $0.state == .unpaired }) {
                pair(computer)
            } else if !pcs.contains(where: { $0.address == address }), !autoAdded {
                // The network search can miss it: add it by its address.
                autoAdded = true
                addPc(address: address)
            }
        }
        if let name = value("-pcPlay"), !autoStarted, !streaming,
           let game = pcGames.first(where: { $0.name.localizedCaseInsensitiveContains(name) }) {
            autoStarted = true
            startPc(game)
        }
    }

    /// `-uiFixture <state>`: fills the screens with sample data so every state
    /// can be checked without a console (welcome, signedout, signin, code,
    /// consoles, cloud, settings, connecting, stream, menu; pcstream, a PC's;
    /// pcpair and pin, PCs to pair).
    func loadFixture(_ name: String) {
        fixture = true
        consoles = [
            XboxConsole(id: "1", name: "Living Room", model: "Xbox Series X", power: "On"),
            XboxConsole(id: "2", name: "Bedroom", model: "Xbox One X", power: "ConnectedStandby"),
        ]
        cloud = ["Forza Horizon 5", "Starfield", "Halo Infinite", "Sea of Thieves", "Hellblade II",
                 "Grounded", "Indiana Jones", "Microsoft Flight Simulator", "Gears 5", "Avowed",
                 "Doom: The Dark Ages", "Palworld"].sorted().enumerated().map { index, name in
            // Sample tiles without covers; the real fields come from the core.
            CloudGame(id: "\(index)", name: name, cover: nil, coverFile: nil, letter: String(name.prefix(1)),
                      monogram: name.split(separator: " ").prefix(2).compactMap(\.first).map(String.init).joined().uppercased(),
                      hue: Double(index * 47 % 360))
        }
        account = .signedIn
        screen = .home
        status = ""
        switch name {
        case "welcome":
            account = .signedOut
            screen = .welcome
        case "signedout":
            // Home without a Microsoft account; `-section` picks the section.
            account = .signedOut
            consoles = []
            cloud = []
        case "signin": account = .signingIn
        case "code":
            account = .signingIn
            device = DeviceCode(url: URL(string: "https://www.microsoft.com/link?otc=K7PMQ2XD"),
                                code: "K7PM-Q2XD", prefilled: true)
        case "cloud": section = .cloud
        case "library":
            // Thirty games: several rows even sideways.
            section = .cloud
            cloud = Self.fixtureNames.indices.map { (index: Int) -> CloudGame in
                let name = Self.fixtureNames[index]
                return CloudGame(id: "l\(index)", name: name, cover: nil, coverFile: nil, letter: String(name.prefix(1)),
                                 monogram: Self.fixtureMonogram(name), hue: Double(index * 37 % 360))
            }
        case "pclibrary":
            // A paired PC that runs Amber Coast, first by name, and another PC to pair above its library.
            account = .signedOut
            section = .pcs
            fixturePcs = true
            pcLoading = false
            pcs = [PcComputer(id: "den", name: "Gaming PC", address: "192.0.2.1", state: .paired),
                   PcComputer(id: "attic", name: "Living Room PC", address: "192.0.2.2", state: .unpaired)]
            pcGames = Self.fixtureNames.indices.map { (index: Int) -> PcGame in
                let name = Self.fixtureNames[index]
                return PcGame(id: "p\(index)", name: name, pc: "den", running: name == "Amber Coast", cover: nil,
                              letter: String(name.prefix(1)), monogram: Self.fixtureMonogram(name),
                              hue: Double(index * 37 % 360), shelf: name == "Amber Coast" ? .running : .all)
            }
        case "settings":
            section = .settings
            statsMode = .off
        case "pcpair", "pin":
            // More PCs to pair than fit across; `pin` asks for the PIN.
            account = .signedOut
            section = .pcs
            fixturePcs = true
            pcs = (1...6).map { PcComputer(id: "\($0)", name: "Living Room PC \($0)", address: "192.0.2.\($0)", state: .unpaired) }
            pcLoading = false
            if name == "pin" { pairing = Pairing(name: "Living Room PC 1", pin: "4721") }
        case "connecting", "stream", "menu", "pcstream":
            pcStream = name == "pcstream"
            streamTitle = pcStream ? "Gaming PC" : "Living Room"
            streaming = true
            status = "Starting the Xbox session…"
            firstFrame = name != "connecting"
            // `-statsMode compact` shows the compact overlay.
            statsMode = StatsMode(rawValue: UserDefaults.standard.string(forKey: StatsMode.key) ?? "") ?? .detailed
            menuOpen = name == "menu"
            stats.width = 1280
            stats.height = 720
            stats.decodeFps = 60
            stats.renderFps = 60
            stats.bitrateMbps = 18.5
            stats.rttMs = 3
            stats.network = "wifi"
            stats.decodeMs = 3.9
            stats.submitMs = 1.5
            stats.presentMs = 13.4
            stats.jitterBufferMs = 0.6
            stats.codec = "video/H264"
            var shown = stats.streamStats
            if pcStream {
                // A PC stream as the core counts it, with what it asked the host for.
                (shown.width, shown.height, shown.fps, shown.codec, shown.hdr) = (2552, 1178, 120, 2, 1)
                (shown.bitrate_mbps, shown.requested_mbps) = (29.4, 45)
            }
            overlay = StatsOverlay(shown, core: core)
        default: break
        }
    }

    /// Thirty game names, several rows even sideways.
    private static let fixtureNames = [
        "Amber Coast", "Ash Garden", "Basalt Run", "Brass Hollow", "Cinder Vale", "Copper Sky",
        "Delta Drift", "Dune Sparrow", "Echo Harbor", "Ember Reach", "Fern Station", "Frost Lantern",
        "Glass Tide", "Granite Song", "Harbor Lights", "Hollow Pines", "Iron Meadow", "Ivory Gate",
        "Juniper Line", "Kite Valley", "Lumen Fields", "Maple Signal", "Nickel Bay", "Onyx Trail",
        "Paper Comet", "Quartz Isle", "Rust Orchard", "Slate Canyon", "Tidal Forge", "Velvet Peak",
    ]

    private static func fixtureMonogram(_ name: String) -> String {
        name.split(separator: " ").compactMap(\.first).map(String.init).joined()
    }
    #endif
}

/// The statistics overlay: its pills and its compact line from the core,
/// and whether frames show.
struct StatsOverlay: Equatable {
    var pills: [String] = []
    var compact = ""
    var live = false

    init() {}

    init(_ stats: pw_stream_stats, core: PlaywakeCore) {
        pills = core.statsPills(stats)
        compact = core.statsCompact(stats)
        live = stats.shown_fps > 0 || stats.decoded_fps > 0
    }
}

/// How much of the statistics a stream shows.
enum StatsMode: String, CaseIterable, Decodable {
    case off, compact, detailed

    /// A fixture's mode, given as `-statsMode <mode>`.
    static let key = "statsMode"

    /// The next mode the stream menu's Statistics row steps to.
    var next: StatsMode {
        switch self {
        case .off: .compact
        case .compact: .detailed
        case .detailed: .off
        }
    }

    var title: String {
        switch self {
        case .off: "Off"
        case .compact: "Compact"
        case .detailed: "Detailed"
        }
    }
}
