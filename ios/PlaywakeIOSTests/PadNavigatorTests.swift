import GameController
import SwiftUI
import Testing
@testable import Playwake

@MainActor
private final class Host: PadHost {
    var padScope: PadNavigator.Scope? = .section(.consoles)
    var streamConnecting = false
    var section: SessionController.Section = .consoles {
        didSet { if case .section? = padScope { padScope = .section(section) } }
    }
    var opened: [SessionController.Section] = []
    var stopped = 0

    func open(_ section: SessionController.Section) {
        opened.append(section)
        self.section = section
        padScope = .section(section)
    }

    func stop() { stopped += 1 }
}

@MainActor
private final class Log {
    var entries: [String] = []

    func item(_ id: String, adjustable: Bool = false) -> PadNavigator.Item {
        PadNavigator.Item(id: id, activate: { self.entries.append("activate \(id)") },
                          adjust: adjustable ? { self.entries.append("adjust \(id) \($0)") } : nil)
    }
}

@MainActor
struct PadNavigatorTests {
    private let host = Host()
    private let log = Log()
    private let navigator: PadNavigator

    init() {
        navigator = PadNavigator()
        navigator.attach(host)
    }

    /// A list of two over a grid of five in rows of three.
    private func page(_ ids: [String] = ["a", "b"], grid: [String] = ["g0", "g1", "g2", "g3", "g4"]) -> PadNavigator.Page {
        PadNavigator.Page(groups: [
            PadNavigator.Group(items: ids.map { log.item($0) }),
            PadNavigator.Group(items: grid.map { log.item($0) }, columns: 3),
        ])
    }

    @Test func keyCodesMatchTheCore() {
        #expect(PadKey.up.rawValue == UInt8(PW_KEY_UP))
        #expect(PadKey.accept.rawValue == UInt8(PW_KEY_ACCEPT))
        #expect(PadKey.back.rawValue == UInt8(PW_KEY_BACK))
        #expect(PadKey.nextLetter.rawValue == UInt8(PW_KEY_NEXT_LETTER))
        #expect(PadKey.settings.rawValue == UInt8(PW_KEY_SETTINGS))
        #expect(PadKey.nextTab.rawValue == UInt8(PW_KEY_NEXT_TAB))
    }

    @Test func nothingIsFocusedUntilThePadIsUsed() {
        navigator.set(.section(.consoles), page())
        #expect(navigator.focused == nil)
    }

    @Test func theFirstPressOnlyShowsTheFocus() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        #expect(navigator.focused == "a")
        navigator.handle(.accept)
        #expect(log.entries == ["activate a"])
    }

    @Test func anAcceptBeforeAnyFocusOnlyShowsIt() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.accept)
        #expect(navigator.focused == "a")
        #expect(log.entries.isEmpty)
    }

    @Test func directionsMoveOverGroupsAndGridRows() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        for _ in 0..<2 { navigator.handle(.down) }
        #expect(navigator.focused == "g0")
        navigator.handle(.right)
        navigator.handle(.down)
        #expect(navigator.focused == "g4")
        navigator.handle(.up)
        navigator.handle(.up)
        #expect(navigator.focused == "b")
    }

    @Test func leftAndRightAdjustAValueInsteadOfMoving() {
        navigator.set(.section(.settings), PadNavigator.Page(groups: [
            PadNavigator.Group(items: [log.item("resolution", adjustable: true), log.item("stats")]),
        ]))
        host.padScope = .section(.settings)
        navigator.handle(.down)
        navigator.handle(.right)
        navigator.handle(.left)
        #expect(navigator.focused == "resolution")
        #expect(log.entries == ["adjust resolution 1", "adjust resolution -1"])
    }

    @Test func aFocusedItemThatGoesKeepsThePlace() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        navigator.handle(.down)
        #expect(navigator.focused == "b")
        navigator.set(.section(.consoles), page(["a"]))
        #expect(navigator.focused == "a", "the same place, kept inside")
    }

    @Test func aFocusedItemThatMovesIsFollowed() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        navigator.set(.section(.consoles), page(["new", "a"]))
        #expect(navigator.focused == "a")
    }

    @Test func shouldersCycleTheTabs() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.nextTab)
        #expect(host.section == .cloud)
        navigator.handle(.previousTab)
        navigator.handle(.previousTab)
        #expect(host.section == .settings, "wraps around")
    }

    @Test func aNewTabFocusesItsFirstItemOnceThePadIsInUse() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        navigator.handle(.nextTab)
        navigator.set(.section(.cloud), page(["c1"], grid: []))
        #expect(navigator.focused == "c1")
    }

    @Test func menuOpensSettingsAndGoesBack() {
        navigator.set(.section(.cloud), page())
        host.section = .cloud
        navigator.handle(.settings)
        #expect(host.opened == [.settings])
        navigator.handle(.settings)
        #expect(host.section == .cloud)
    }

    @Test func menuOpensSettingsFromTheWelcome() {
        host.padScope = .welcome
        navigator.handle(.settings)
        #expect(host.opened == [.settings])
    }

    @Test func tabsDoNothingOutsideHome() {
        host.padScope = .welcome
        navigator.handle(.nextTab)
        #expect(host.section == .consoles)
    }

    @Test func pageKeysRunThePageActions() {
        var screen = page()
        screen.back = { log.entries.append("back") }
        screen.search = { log.entries.append("search") }
        screen.refresh = { log.entries.append("refresh") }
        navigator.set(.section(.consoles), screen)
        for key in [PadKey.back, .search, .refresh] { navigator.handle(key) }
        #expect(log.entries == ["back", "search", "refresh"])
    }

    @Test func triggersJumpToTheLetterThePageNames() {
        var screen = page()
        screen.letter = { id, direction in direction > 0 ? "g3" : "g\(id.count)" }
        navigator.set(.section(.consoles), screen)
        navigator.handle(.down)
        navigator.handle(.nextLetter)
        #expect(navigator.focused == "g3")
        navigator.handle(.previousLetter)
        #expect(navigator.focused == "g2")
    }

    @Test func aDialogTakesAAndBAndNothingElse() {
        navigator.set(.section(.consoles), page())
        navigator.handle(.down)
        navigator.showDialog("ask", .init(accept: { log.entries.append("yes") }, cancel: { log.entries.append("no") }))
        navigator.handle(.down)
        navigator.handle(.nextTab)
        navigator.handle(.accept)
        navigator.handle(.back)
        #expect(navigator.focused == "a")
        #expect(host.section == .consoles)
        #expect(log.entries == ["yes", "no"])
        navigator.hideDialog("ask")
        navigator.handle(.accept)
        #expect(log.entries == ["yes", "no", "activate a"])
    }

    @Test func aGuardedDialogIgnoresAQuickAccept() {
        var clock: TimeInterval = 10
        let navigator = PadNavigator(clock: { clock })
        navigator.attach(host)
        navigator.showDialog("sign out", .init(accept: { log.entries.append("yes") }, cancel: nil, guarded: true))
        clock += 0.5
        navigator.handle(.accept)
        #expect(log.entries.isEmpty)
        clock += 0.6
        navigator.handle(.accept)
        #expect(log.entries == ["yes"])
    }

    @Test func backCancelsAConnectingStream() {
        host.padScope = nil
        host.streamConnecting = true
        navigator.handle(.accept)
        navigator.handle(.back)
        #expect(host.stopped == 1)
    }

    @Test func aStreamTakesNoMenuKeys() {
        navigator.set(.section(.consoles), page())
        host.padScope = nil
        navigator.handle(.down)
        navigator.handle(.back)
        navigator.handle(.nextTab)
        #expect(navigator.focused == nil)
        #expect(host.stopped == 0)
        #expect(host.section == .consoles)
    }
}

/// A controller's buttons through `Gamepad` and the core to the menu.
@MainActor
struct PadNavigatorPollingTests {
    private let host = Host()
    private let log = Log()
    private let controller = GCController.withExtendedGamepad()
    private let gamepad = Gamepad(kind: { _ in .physical })

    private func navigator(active: Bool = true) -> PadNavigator {
        var clock: TimeInterval = 0
        let navigator = PadNavigator(gamepad: gamepad, clock: { clock += 0.016; return clock }, isActive: { active })
        navigator.attach(host)
        navigator.set(.section(.consoles), PadNavigator.Page(groups: [
            PadNavigator.Group(items: [log.item("a"), log.item("b")]),
        ]))
        return navigator
    }

    /// Changes the pad and waits until `Gamepad` reads `bit` as `held`: an
    /// adopted controller takes values on its handler queue.
    private func change(_ apply: () -> Void, _ bit: UInt16, held: Bool) async {
        apply()
        for _ in 0..<200 where (gamepad.snapshot().buttons & bit != 0) != held {
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    private func pressA(_ pad: GCExtendedGamepad, _ navigator: PadNavigator) async {
        await change({ pad.buttonA.setValue(1) }, Gamepad.Button.south, held: true)
        navigator.tick()
        await change({ pad.buttonA.setValue(0) }, Gamepad.Button.south, held: false)
        navigator.tick()
    }

    private func pressDown(_ pad: GCExtendedGamepad, _ navigator: PadNavigator) async {
        await change({ pad.dpad.setValueForXAxis(0, yAxis: -1) }, Gamepad.Button.dpadDown, held: true)
        navigator.tick()
        await change({ pad.dpad.setValueForXAxis(0, yAxis: 0) }, Gamepad.Button.dpadDown, held: false)
        navigator.tick()
    }

    @Test func dPadAndAWorkTheMenu() async {
        gamepad.adopt(controller)
        let navigator = navigator()
        navigator.tick()
        guard let pad = controller.extendedGamepad else { Issue.record("no extended profile"); return }
        await pressDown(pad, navigator)
        await pressDown(pad, navigator)
        await pressA(pad, navigator)
        #expect(navigator.focused == "b")
        #expect(log.entries == ["activate b"])
    }

    @Test func theButtonHeldWhenTheMenuReturnsDoesNothing() async {
        gamepad.adopt(controller)
        let navigator = navigator()
        guard let pad = controller.extendedGamepad else { Issue.record("no extended profile"); return }
        navigator.tick()
        await change({ pad.buttonA.setValue(1) }, Gamepad.Button.south, held: true)
        host.padScope = nil
        navigator.tick()
        host.padScope = .section(.consoles)
        navigator.tick()
        navigator.tick()
        await change({ pad.buttonA.setValue(0) }, Gamepad.Button.south, held: false)
        navigator.tick()
        #expect(navigator.focused == nil)
        #expect(log.entries.isEmpty)
    }

    /// Two pads of one model: the one left takes over with A already held.
    @Test func aPadTakingOverWithAButtonHeldDoesNotPressIt() async {
        let other = GCController.withExtendedGamepad()
        other.extendedGamepad?.buttonA.setValue(1)
        gamepad.adopt(controller)
        let navigator = navigator()
        navigator.start()
        navigator.tick()
        gamepad.disconnected(controller, remaining: [other])
        await change({}, Gamepad.Button.south, held: true)
        navigator.tick()
        navigator.tick()
        #expect(navigator.focused == nil)
        #expect(log.entries.isEmpty)
    }

    @Test func anInactiveAppTakesNoKeys() async {
        gamepad.adopt(controller)
        let navigator = navigator(active: false)
        navigator.tick()
        guard let pad = controller.extendedGamepad else { Issue.record("no extended profile"); return }
        await pressDown(pad, navigator)
        #expect(navigator.focused == nil)
    }
}

struct PadHelperTests {
    @Test func pickersStepAndStopAtTheEnds() {
        #expect(padCycle([720, 1080, 1440], 1080, 1) == 1440)
        #expect(padCycle([720, 1080, 1440], 1440, 1) == 1440)
        #expect(padCycle([720, 1080, 1440], 720, -1) == 720)
    }

    @Test func aPressGoesRoundFromTheLastValue() {
        #expect(padCycle([720, 1080, 1440], 1440, 1, wraps: true) == 720)
        #expect(padCycle([720, 1080, 1440], 720, -1, wraps: true) == 1440)
    }

    @Test func theTriggersJumpByTheCoresLetters() {
        let games = ["Avowed", "Alan Wake", "Balatro", "Celeste"].enumerated().map { index, name in
            CloudGame(id: "\(index)", name: name, cover: nil, coverFile: nil, letter: String(name.prefix(1)), monogram: "", hue: 0)
        }
        #expect(letterJump(games, from: "0", 1) == "2")
        #expect(letterJump(games, from: "3", -1) == "2")
        #expect(letterJump(games, from: "3", 1) == "3")
        #expect(letterJump(games, from: "gone", 1) == nil)
    }
}

struct PadRevealTests {
    private let visible: ClosedRange<CGFloat> = 100...400

    @Test func anItemSeenWholeDoesNotScroll() {
        #expect(PadReveal.anchor(item: 150...300, visible: visible) == nil)
    }

    /// The selection frame counts: an item touching a bar is not seen whole.
    @Test func anItemAgainstABarScrolls() {
        #expect(PadReveal.anchor(item: 102...250, visible: visible) != nil)
        #expect(PadReveal.anchor(item: 250...398, visible: visible) != nil)
    }

    /// The anchor lines the item up with the same point of the visible part:
    /// it starts `anchor * room` into it, `room` the space left beside it.
    @Test func anItemAboveGoesJustBelowTheTopBar() throws {
        let anchor = try #require(PadReveal.anchor(item: 40...240, visible: visible))
        #expect(abs(anchor * 100 - PadReveal.margin) < 0.001)
    }

    @Test func anItemBelowGoesJustAboveTheBottomBar() throws {
        let anchor = try #require(PadReveal.anchor(item: 380...580, visible: visible))
        #expect(abs(anchor * 100 - (100 - PadReveal.margin)) < 0.001)
    }

    /// No room for a margin at both ends, or none at all: the middle, so the
    /// selection frame is not pushed past one bar.
    @Test func anItemThatBarelyFitsGoesToTheMiddle() {
        #expect(PadReveal.anchor(item: 0...290, visible: visible) == 0.5)
        #expect(PadReveal.anchor(item: 0...320, visible: visible) == 0.5)
    }
}

struct LibraryColumnsTests {
    /// Upright, the width decides: 140-point tiles. The sizes are an iPhone
    /// 17 Pro's grid between the bars.
    @Test func anUprightPhoneKeepsTwoColumns() {
        #expect(LibraryGrid<CloudGame, EmptyView>.columns(width: 368, height: 563) == 2)
    }

    /// Sideways the rows are short: more, narrower tiles so a row fits.
    @Test func aRowFitsTheHeightBetweenTheBars() {
        let width: CGFloat = 716, height: CGFloat = 200
        let columns = LibraryGrid<CloudGame, EmptyView>.columns(width: width, height: height)
        let tile = (width - 40 - 16 * CGFloat(columns - 1)) / CGFloat(columns)
        #expect(tile * 3 / 2 + coverNameHeight + 2 * PadReveal.margin <= height)
        #expect(columns > LibraryGrid<CloudGame, EmptyView>.columns(width: width, height: 2000))
    }
}
