import UIKit
import XCTest

/// The menus with a controller: `-padScript` presses the keys a pad's
/// buttons give, through the same navigator.
final class PadNavigationUITests: XCTestCase {
    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    @MainActor
    private func launch(_ fixture: String, script: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", fixture, "-padScript", script]
        app.launch()
        return app
    }

    @MainActor
    private func waitFor(_ format: String, _ element: XCUIElement, timeout: TimeInterval = 20) -> Bool {
        waitFor(NSPredicate(format: format), element, timeout: timeout)
    }

    @MainActor
    private func waitFor(_ predicate: NSPredicate, _ element: XCUIElement, timeout: TimeInterval = 20) -> Bool {
        let expectation = XCTNSPredicateExpectation(predicate: predicate, object: element)
        return XCTWaiter().wait(for: [expectation], timeout: timeout) == .completed
    }

    /// Down and Right through the cloud grid to its last game, below the
    /// screen, then RB to the next tab.
    @MainActor
    func testTheDPadWalksTheLibraryAndTheShouldersSwitchTabs() {
        let app = launch("cloud", script: "down,right,down,down,down,down,down,pause,nextTab")
        let last = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Starfield'")).firstMatch
        XCTAssertTrue(waitFor("isSelected == true", last), "the selection did not reach the last game")
        XCTAssertTrue(last.isHittable, "the selected game was not scrolled onto the screen")
        let first = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Avowed'")).firstMatch
        XCTAssertFalse(first.exists && first.isSelected)
        attachScreenshot("pad-cloud")
        XCTAssertTrue(app.navigationBars["PC"].waitForExistence(timeout: 10), "RB did not open the next tab")
    }

    /// Down to the statistics switch and A flips it.
    @MainActor
    func testAFlipsTheSelectedSettingsSwitch() {
        let app = launch("settings", script: "down,accept")
        let stats = app.switches["Statistics overlay"]
        XCTAssertTrue(stats.waitForExistence(timeout: 20))
        let before = stats.value as? String
        XCTAssertTrue(waitFor("isSelected == true", stats), "the switch was not selected")
        XCTAssertTrue(waitFor(NSPredicate(format: "value != %@", before ?? ""), stats), "A did not flip the switch")
        attachScreenshot("pad-settings")
    }

    /// A on Sign out, two rows above the PC's, asks; B answers with Cancel.
    @MainActor
    func testBCancelsTheSignOutQuestion() {
        let app = launch("settings", script: Array(repeating: "down", count: 14).joined(separator: ",") + ",up,up,accept,pause,back")
        let confirm = app.buttons["Sign out"]
        XCTAssertTrue(confirm.waitForExistence(timeout: 30), "A did not ask about signing out")
        XCTAssertTrue(waitFor("exists == false", confirm, timeout: 10), "B did not close the question")
        XCTAssertTrue(app.buttons["Sign out of Microsoft"].exists, "B signed out")
    }

    /// Right along a row of PCs to pair wider than the screen.
    @MainActor
    func testTheSelectionScrollsAlongTheRowOfPcsToPair() {
        let app = launch("pcpair", script: Array(repeating: "right", count: 6).joined(separator: ","))
        let last = app.buttons["Pair Living Room PC 6"]
        XCTAssertTrue(last.waitForExistence(timeout: 20))
        XCTAssertTrue(waitFor("isSelected == true", last), "the selection did not reach the last PC")
        XCTAssertTrue(last.isHittable, "the selected PC was not scrolled onto the screen")
    }

    /// B closes the PIN alert, and the controller works the screen again.
    @MainActor
    func testBClosesThePinAlert() {
        let app = launch("pin", script: "pause,back,pause,down")
        let pin = app.alerts["Enter the PIN in Sunshine"]
        XCTAssertTrue(pin.waitForExistence(timeout: 20), "the PIN alert did not show")
        XCTAssertTrue(waitFor("exists == false", pin, timeout: 15), "B did not close the PIN alert")
        XCTAssertTrue(waitFor("isSelected == true", app.buttons["Pair Living Room PC 1"], timeout: 10),
                      "the controller did not work the screen after the alert")
    }

    /// Up from the bottom of the library: the selected game ends whole
    /// between the navigation bar and the tab bar.
    @MainActor
    func testUpKeepsTheSelectedGameBetweenTheBars() {
        let app = launch("cloud", script: "down,right,down,down,down,down,down,pause,up,up,up,up")
        let game = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Gears 5'")).firstMatch
        XCTAssertTrue(waitFor("isSelected == true", game, timeout: 30), "the selection did not come back up")
        _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the scroll settles")], timeout: 1.5)
        assertBetweenTheBars(game, app)
    }

    /// The same in Settings, a Form: down to its last row and back up.
    @MainActor
    func testUpKeepsTheSelectedSettingsRowBetweenTheBars() {
        let downs = Array(repeating: "down", count: 12).joined(separator: ",")
        let ups = Array(repeating: "up", count: 12).joined(separator: ",")
        let app = launch("settings", script: downs + ",pause," + ups)
        let stats = app.switches["Statistics overlay"]
        XCTAssertTrue(stats.waitForExistence(timeout: 20))
        // The keys take about 15 s once the screen is up.
        _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the keys are pressed")], timeout: 20)
        XCTAssertTrue(stats.isSelected, "the selection did not come back to the first row")
        assertBetweenTheBars(stats, app)
    }

    @MainActor
    private func assertBetweenTheBars(_ element: XCUIElement, _ app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let top = app.navigationBars.firstMatch.frame.maxY
        let bottom = app.tabBars.firstMatch.frame.minY
        let frame = element.frame
        XCTAssertGreaterThanOrEqual(frame.minY, top - 1, "under the navigation bar: \(frame) vs \(top)", file: file, line: line)
        XCTAssertLessThanOrEqual(frame.maxY, bottom + 1, "under the tab bar: \(frame) vs \(bottom)", file: file, line: line)
    }

    /// Games scrolled under the bar do not show through it, up to the top
    /// of the screen.
    @MainActor
    func testTheNavigationBarHidesTheGamesUnderIt() throws {
        let app = launch("cloud", script: "down,right,down,down")
        let game = app.buttons.matching(NSPredicate(format: "label CONTAINS 'Halo Infinite'")).firstMatch
        XCTAssertTrue(waitFor("isSelected == true", game, timeout: 30))
        _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the scroll settles")], timeout: 1.5)
        let bar = app.navigationBars.firstMatch.frame
        let width = app.windows.firstMatch.frame.width
        var points: [CGPoint] = []
        for step in stride(from: 0.05, through: 0.95, by: 0.05) {
            points.append(CGPoint(x: width * step, y: bar.maxY - 2))
        }
        for step in stride(from: 0.4, through: 0.6, by: 0.05) {
            points.append(CGPoint(x: width * step, y: bar.minY / 2))
        }
        let screenshot = XCUIScreen.main.screenshot()
        let off = try Self.pointsOffColor(screenshot.image, points, red: 0x16, green: 0x18, blue: 0x18)
        add(XCTAttachment(screenshot: screenshot))
        XCTAssertTrue(off.isEmpty, "the bar shows what is under it at \(off)")
    }

    /// A pad with a long name: a compact mark that leaves the title centred
    /// and the bar's buttons alone; Settings names it in full.
    @MainActor
    func testALongControllerNameLeavesTheBarAlone() {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "cloud", "-fakeController", "OhSnap MCON I Wireless Pro Controller"]
        app.launch()
        let badge = app.navigationBars.firstMatch.descendants(matching: .any).matching(identifier: "controllerBadge").firstMatch
        XCTAssertTrue(badge.waitForExistence(timeout: 20), "no controller mark in the bar")
        XCTAssertLessThanOrEqual(badge.frame.width, 56, "the mark is not compact: \(badge.frame)")
        XCTAssertTrue(badge.label.contains("OhSnap MCON I Wireless Pro Controller"), "the mark does not name the pad: \(badge.label)")
        app.tabBars.buttons["Settings"].tap()
        let named = app.descendants(matching: .any).matching(NSPredicate(
            format: "label CONTAINS 'OhSnap MCON I Wireless Pro Controller' AND identifier != 'controllerBadge'")).firstMatch
        XCTAssertTrue(named.waitForExistence(timeout: 10), "Settings does not name the pad in full")
    }

    /// The points of `image` (in points) whose colour is off `red, green, blue`.
    private static func pointsOffColor(_ image: UIImage, _ points: [CGPoint], red: Int, green: Int, blue: Int) throws -> [CGPoint] {
        let cgImage = try XCTUnwrap(image.cgImage)
        let width = cgImage.width, height = cgImage.height
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let context = try XCTUnwrap(CGContext(data: &pixels, width: width, height: height, bitsPerComponent: 8,
                                              bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
        let scale = CGFloat(width) / image.size.width
        return points.filter { point in
            let x = min(Int(point.x * scale), width - 1), y = min(Int(point.y * scale), height - 1)
            let at = (y * width + x) * 4
            return abs(Int(pixels[at]) - red) > 12 || abs(Int(pixels[at + 1]) - green) > 12 || abs(Int(pixels[at + 2]) - blue) > 12
        }
    }

    @MainActor
    private func attachScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
