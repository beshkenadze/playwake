import Testing
@testable import Playwake

/// Core events through a controller of its own; the app's gets the core's
/// events back afterwards.
@MainActor
@Suite(.serialized)
struct SessionFlowTests {
    private func withController(_ body: (SessionController) throws -> Void) rethrows {
        let core = PlaywakeCore.shared
        let previous = core.onEvent
        defer { core.onEvent = previous }
        try body(SessionController())
    }

    @Test func anUnreadableSavedSignInLeavesTheSplashAndShowsOnlyOnXbox() {
        withController { controller in
            controller.handle(.error("Could not read saved Microsoft sign-in"))
            #expect(controller.account == .signedOut)
            #expect(controller.xboxError == "Could not read saved Microsoft sign-in")
            #expect(controller.screen != .splash)
            #expect(controller.status.isEmpty)
        }
    }

    /// The Mac's Settings command while the saved sign-in is still read.
    @Test(.enabled(if: !PlaywakeCore.shared.hasPairedPc))
    func aSectionAskedForDuringTheSplashOpensHomeAndStays() throws {
        try withController { controller in
            try #require(controller.screen == .splash)
            controller.open(.settings)
            #expect(controller.screen == .home)
            controller.handle(.signedOut)
            #expect(controller.screen == .home)
            #expect(controller.section == .settings)
        }
    }

    @Test func aPcThatRunsAnotherAppAsksBeforeTheStartEndsIt() throws {
        let refused = PlaywakeCore.event(#"{"event":"pcEnded","session":3,"error":"The PC is running another app","#
            + #""other":{"app":1,"name":"Desktop"}}"#)
        guard case .pcEnded(let session, let error, let other)? = refused else { throw Unexpected() }
        #expect(session == 3 && error == "The PC is running another app")
        let desktop = try #require(other)
        #expect(desktop == PcOtherApp(app: 1, name: "Desktop"))
        let game = PcGame(id: "gamestream://den/2", name: "Steam", pc: "den", running: false, cover: nil,
                          letter: "S", monogram: "S", hue: 0)
        #expect(SessionController.replaceAsked(after: .pc(game), other: desktop)
                == SessionController.PcReplace(game: game, other: desktop))
        // A stream that ended for another reason asks nothing.
        guard case .pcEnded(_, _, let none)? = PlaywakeCore.event(
            #"{"event":"pcEnded","session":3,"error":"Lost the PC","other":null}"#) else { throw Unexpected() }
        #expect(none == nil)
        #expect(SessionController.replaceAsked(after: .pc(game), other: nil) == nil)
    }

    private struct Unexpected: Error {}

    /// The game the core files as running has a shelf of its own, and all
    /// the games are the others, by name; the letters jump over those only.
    /// A search lists every match together.
    @Test func theRunningGameHasAShelfOfItsOwnUntilASearch() throws {
        func game(_ id: String, _ name: String, _ shelf: String) -> String {
            #"{"id":"\#(id)","name":"\#(name)","pc":"den","running":\#(shelf == "running"),"shelf":"\#(shelf)","#
                + #""cover":null,"letter":"\#(name.prefix(1))","monogram":"\#(name.prefix(1))","hue":0}"#
        }
        let event = #"{"event":"pcs","pcs":[],"games":["# + game("a", "Ash", "all") + "," + game("b", "Ball", "running")
            + "," + game("c", "Cove", "all") + "]}"
        guard case .pcs(_, let games)? = PlaywakeCore.event(event) else { throw Unexpected() }
        let shelves = PcShelves(games, query: "")
        #expect(shelves.running.map(\.id) == ["b"])
        #expect(shelves.all.map(\.id) == ["a", "c"])
        #expect(letterJump(shelves.all, from: "a", 1) == "c")
        let found = PcShelves(games, query: "Ball")
        #expect(found.running.isEmpty)
        #expect(found.all.map(\.id) == ["b"])
    }

    /// A PC stream that broke off after it played starts again by the core's
    /// rule, three times; one the PC wants another app ended for, an Xbox
    /// stream and a stream that ended without an error do not.
    @Test func aBrokenPcStreamStartsAgainByTheCoresRule() {
        let game = PcGame(id: "gamestream://den/2", name: "Steam", pc: "den", running: true, cover: nil,
                          letter: "S", monogram: "S", hue: 0)
        let lost = "Lost the PC"
        #expect(SessionController.retried(after: lost, target: .pc(game), hadVideo: true, retries: 0, asks: false) == game)
        #expect(SessionController.retried(after: lost, target: .pc(game), hadVideo: false, retries: 1, asks: false) == game)
        #expect(SessionController.retried(after: lost, target: .pc(game), hadVideo: true, retries: 3, asks: false) == nil)
        #expect(SessionController.retried(after: lost, target: .pc(game), hadVideo: false, retries: 0, asks: false) == nil)
        #expect(SessionController.retried(after: lost, target: .pc(game), hadVideo: true, retries: 0, asks: true) == nil)
        #expect(SessionController.retried(after: nil, target: .pc(game), hadVideo: true, retries: 0, asks: false) == nil)
        #expect(SessionController.retried(after: lost, target: nil, hadVideo: true, retries: 0, asks: false) == nil)
        #expect(SessionController.retryStatus(2) == "Lost the PC · reconnecting 2/3…")
    }

    @Test func aPcSearchMessageGoesOnceThePcsCome() {
        withController { controller in
            controller.addPc(address: "192.0.2.1")
            #expect(!controller.pcStatus.isEmpty)
            controller.handle(.pcs(computers: [], games: []))
            #expect(controller.pcStatus.isEmpty)
        }
    }
}

struct PlayableConsoleTests {
    private func console(_ power: String) -> XboxConsole {
        XboxConsole(id: "1", name: "Den", model: "Xbox Series X", power: power)
    }

    /// The controller's A reads the console when pressed, not when the
    /// screen listed it.
    @Test func aConsoleThatCameOnStarts() {
        #expect(SessionController.playable([console("On")], id: "1")?.power == "On")
        #expect(SessionController.playable([console("ConnectedStandby")], id: "1") != nil)
    }

    @Test func anOfflineOrGoneConsoleDoesNot() {
        #expect(SessionController.playable([console("Off")], id: "1") == nil)
        #expect(SessionController.playable([console("On")], id: "2") == nil)
    }
}
