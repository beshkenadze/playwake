import Testing
@testable import Playwake

/// The controller buttons and chords come from the core's table.
struct ButtonTableTests {
    @Test func theButtonsAreTheWireFormatsBits() {
        typealias B = Gamepad.Button
        #expect([B.guide, B.menu, B.view, B.south, B.east, B.west, B.north]
                == [2, 4, 8, 16, 32, 64, 128])
        #expect([B.dpadUp, B.dpadDown, B.dpadLeft, B.dpadRight, B.leftShoulder, B.rightShoulder, B.leftThumb, B.rightThumb]
                == [256, 512, 1024, 2048, 4096, 8192, 16384, 32768])
    }

    @Test func theChordsReadAsOnSteamOS() {
        #expect(PlaywakeCore.chordLabel(0) == "View + Menu")
        #expect(PlaywakeCore.chordLabel(1) == "View + Menu + LB + RB")
        #expect(PlaywakeCore.chordLabel(2) == "View + LB + RB + X")
    }
}
