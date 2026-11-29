import Combine
import QuartzCore
import SwiftUI
import UIKit

/// A menu command from the controller: the core's `PW_KEY_*` codes.
enum PadKey: UInt8, CaseIterable {
    case up, down, left, right, accept, back, quit, search, previousLetter, nextLetter, settings, refresh, previousTab, nextTab
}

/// The pad's state to menu keys by the core (`core/src/menu.rs`), the same
/// mapping as on SteamOS, with a held direction repeating.
final class MenuPad {
    private let keys = pw_menu_pad_new()

    deinit { pw_menu_pad_free(keys) }

    func reset() { pw_menu_pad_reset(keys) }

    func feed(_ pad: Gamepad.Snapshot, nowMs: Double) -> [PadKey] {
        var wire = pw_pad(axes: (pad.axes[0], pad.axes[1], pad.axes[2], pad.axes[3]),
                          buttons: pad.buttons, lt: pad.lt, rt: pad.rt)
        var out = [UInt8](repeating: 0, count: PadKey.allCases.count)
        let count = pw_menu_pad_feed(keys, &wire, nowMs, &out, out.count)
        return out.prefix(count).compactMap(PadKey.init(rawValue:))
    }
}

/// What the navigator needs from the app: where the screen is, and the tabs.
@MainActor
protocol PadHost: AnyObject {
    /// The screen that takes menu keys; nil while a stream or the splash is up.
    var padScope: PadNavigator.Scope? { get }
    /// A stream is connecting and its menu is shut: B cancels it.
    var streamConnecting: Bool { get }
    var section: SessionController.Section { get set }
    func open(_ section: SessionController.Section)
    func stop()
}

/// Moves a selection over the screens outside a stream with a controller:
/// the d-pad or the left stick moves it, A runs it, B goes back, the
/// shoulders switch tabs and Menu opens Settings, as on SteamOS. Screens
/// describe their items with `set`; the core decides where the selection goes.
@MainActor
final class PadNavigator: ObservableObject {
    enum Scope: Hashable {
        case welcome, signIn
        case section(SessionController.Section)
    }

    struct Item {
        let id: String
        var activate: () -> Void
        /// Left and Right change the value instead of moving: a picker.
        var adjust: ((Int) -> Void)?

        init(id: String, activate: @escaping () -> Void, adjust: ((Int) -> Void)? = nil) {
            self.id = id
            self.activate = activate
            self.adjust = adjust
        }
    }

    /// Items in rows of `columns`; a screen's groups are shown top to bottom.
    struct Group {
        var items: [Item]
        var columns = 1
        /// Up or Down into it reaches the start of a row, whatever the column.
        var rowStart = false
    }

    struct Page {
        var groups: [Group]
        var back: (() -> Void)?
        var search: (() -> Void)?
        var refresh: (() -> Void)?
        /// The item of the next (1) or previous (-1) letter from an item.
        var letter: ((String, Int) -> String?)?

        /// Changes when the items or their layout do.
        var signature: [String] {
            groups.map { "\($0.columns):" + $0.items.map(\.id).joined(separator: "\u{1F}") }
        }
    }

    /// A system alert or sheet: only A and B, to its buttons.
    struct Dialog {
        var accept: (() -> Void)?
        var cancel: (() -> Void)?
        /// A destructive choice: A counts only a second after it shows, so a
        /// quick double press does not confirm it.
        var guarded = false
    }

    static let shared = PadNavigator()

    /// The selected item; nil until the controller is used.
    @Published private(set) var focused: String?

    private weak var host: PadHost?
    private let gamepad: Gamepad
    private let clock: () -> TimeInterval
    private let isActive: @MainActor () -> Bool
    private let pad = MenuPad()
    /// Each screen's page and the view that described it.
    private var pages: [Scope: (owner: UUID?, page: Page)] = [:]
    private var dialogs: [(id: String, dialog: Dialog, shown: TimeInterval)] = []
    private var inUse = false
    private var position = pw_focus(group: 0, index: 0)
    private var focusScope: Scope?
    private var beforeSettings = SessionController.Section.consoles
    private var timer: Timer?
    private var connection: AnyCancellable?

    init(gamepad: Gamepad = .shared,
         clock: @escaping () -> TimeInterval = CACurrentMediaTime,
         isActive: @escaping @MainActor () -> Bool = { @MainActor in UIApplication.shared.applicationState == .active }) {
        self.gamepad = gamepad
        self.clock = clock
        self.isActive = isActive
    }

    deinit {
        timer?.invalidate()
    }

    func attach(_ host: PadHost) {
        self.host = host
    }

    /// Reads the controller while a physical one is connected, and from
    /// scratch when another one takes over.
    func start() {
        guard connection == nil else { return }
        connection = gamepad.$connected.sink { [weak self] connected in
            self?.listen(connected != nil)
        }
    }

    private func listen(_ on: Bool) {
        timer?.invalidate()
        timer = nil
        pad.reset()
        guard on else { return }
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    /// One input tick: the pad's keys, outside a playing stream and only
    /// while Playwake is the active app.
    func tick() {
        guard isActive(), let host, host.padScope != nil || host.streamConnecting else {
            pad.reset()
            return
        }
        for key in pad.feed(gamepad.snapshot(), nowMs: clock() * 1000) { handle(key) }
    }

    func set(_ scope: Scope, _ page: Page, owner: UUID? = nil) {
        pages[scope] = (owner, page)
        if scope == host?.padScope { _ = sync() }
    }

    /// Forgets a screen's page unless another view has described it since.
    func remove(_ scope: Scope, owner: UUID) {
        if pages[scope]?.owner == owner { pages[scope] = nil }
    }

    func showDialog(_ id: String, _ dialog: Dialog) {
        hideDialog(id)
        dialogs.append((id, dialog, clock()))
    }

    func hideDialog(_ id: String) {
        dialogs.removeAll { $0.id == id }
    }

    func handle(_ key: PadKey) {
        guard let host else { return }
        if let top = dialogs.last {
            switch key {
            case .accept where !top.dialog.guarded || clock() - top.shown >= 1: top.dialog.accept?()
            case .back: top.dialog.cancel?()
            default: break
            }
            return
        }
        guard let scope = host.padScope else {
            if key == .back && host.streamConnecting { host.stop() }
            return
        }
        switch key {
        case .previousTab, .nextTab:
            guard case .section(let section) = scope else { return }
            let all = SessionController.Section.allCases
            let index = all.firstIndex(of: section) ?? 0
            host.section = all[(index + (key == .nextTab ? 1 : -1) + all.count) % all.count]
            return
        case .settings:
            if scope == .section(.settings) {
                host.section = beforeSettings
            } else if scope != .signIn {
                if case .section(let section) = scope { beforeSettings = section }
                host.open(.settings)
            }
            return
        default:
            break
        }
        let revealing = !inUse && [.up, .down, .left, .right, .accept].contains(key)
        inUse = true
        guard let page = sync(), !revealing else { return }
        let item = focused.flatMap { Self.item($0, in: page) }
        switch key {
        case .accept: item?.activate()
        case .back: page.back?()
        case .search: page.search?()
        case .refresh: page.refresh?()
        case .left where item?.adjust != nil, .right where item?.adjust != nil: item?.adjust?(key == .right ? 1 : -1)
        case .up, .down, .left, .right: step(key, in: page)
        case .previousLetter, .nextLetter:
            if let focused, let target = page.letter?(focused, key == .nextLetter ? 1 : -1) { focus(target, in: page) }
        default: break
        }
    }

    /// The current screen's page, with the selection inside it once the pad
    /// is in use: the same item, or the same place if the item went.
    private func sync() -> Page? {
        guard let scope = host?.padScope, let page = pages[scope]?.page else { return nil }
        if scope != focusScope {
            focusScope = scope
            position = pw_focus(group: 0, index: 0)
            focused = nil
        }
        guard inUse else { return page }
        if let focused, let found = Self.position(of: focused, in: page) {
            position = found
        } else {
            step(.accept, in: page)
        }
        return page
    }

    /// Moves `position` by the core and selects the item there.
    private func step(_ key: PadKey, in page: Page) {
        let counts = page.groups.map { UInt32($0.items.count) }
        let columns = page.groups.map { UInt32(max($0.columns, 1)) }
        let rowStarts = page.groups.map(\.rowStart)
        pw_menu_step(counts, columns, rowStarts, counts.count, &position, key.rawValue)
        let group = Int(position.group), index = Int(position.index)
        let id = page.groups.indices.contains(group) && page.groups[group].items.indices.contains(index)
            ? page.groups[group].items[index].id : nil
        if focused != id { focused = id }
    }

    private func focus(_ id: String, in page: Page) {
        guard let found = Self.position(of: id, in: page) else { return }
        position = found
        focused = id
    }

    #if DEBUG
    /// `-padScript down,down,accept`: UI tests press menu keys (and `pause`)
    /// once the first screen has described its items, as a controller would.
    func runScript() {
        let arguments = ProcessInfo.processInfo.arguments
        guard let at = arguments.firstIndex(of: "-padScript"), at + 1 < arguments.count else { return }
        let steps = arguments[at + 1].split(separator: ",").map(String.init)
        Task { @MainActor in
            var waited = 0
            while host?.padScope.flatMap({ pages[$0] }) == nil, waited < 100 {
                waited += 1
                try? await Task.sleep(for: .milliseconds(100))
            }
            try? await Task.sleep(for: .seconds(1.5))
            for step in steps {
                if let key = PadKey.allCases.first(where: { "\($0)" == step }) { handle(key) }
                try? await Task.sleep(for: .milliseconds(step == "pause" ? 1500 : 500))
            }
        }
    }
    #endif

    private static func position(of id: String, in page: Page) -> pw_focus? {
        for (group, items) in page.groups.map(\.items).enumerated() {
            if let index = items.firstIndex(where: { $0.id == id }) {
                return pw_focus(group: UInt32(group), index: UInt32(index))
            }
        }
        return nil
    }

    private static func item(_ id: String, in page: Page) -> Item? {
        page.groups.lazy.flatMap(\.items).first { $0.id == id }
    }
}

#if DEBUG
/// `-padKeys`: UI tests press menu keys one at a time with Control-Option
/// and an arrow or Return, and look at the screen after each.
struct PadKeyShortcuts: View {
    var body: some View {
        Group {
            key(.up, .upArrow)
            key(.down, .downArrow)
            key(.left, .leftArrow)
            key(.right, .rightArrow)
            key(.accept, .return)
        }
        .opacity(0)
        .accessibilityHidden(true)
    }

    private func key(_ pad: PadKey, _ key: KeyEquivalent) -> some View {
        Button("\(pad)") { PadNavigator.shared.handle(pad) }
            .keyboardShortcut(key, modifiers: [.control, .option])
    }
}
#endif
