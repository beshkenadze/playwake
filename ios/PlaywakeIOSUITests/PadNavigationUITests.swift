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

    /// Down to the statistics mode and A steps it from Off to Compact.
    @MainActor
    func testAStepsTheSelectedStatisticsMode() {
        let app = launch("settings", script: "down,accept")
        let stats = app.descendants(matching: .any)["statsMode"].firstMatch
        XCTAssertTrue(stats.waitForExistence(timeout: 20))
        XCTAssertTrue(waitFor("isSelected == true", stats), "the mode was not selected")
        let compact = NSPredicate(format: "label CONTAINS 'Compact' OR value CONTAINS 'Compact'")
        XCTAssertTrue(waitFor(compact, stats), "A did not step the mode to Compact (the fixture starts it off)")
        attachScreenshot("pad-settings")
    }

    /// A on Sign out, above the PC's four rows (resolution, frame rate,
    /// bitrate, HDR), asks; B answers with Cancel.
    @MainActor
    func testBCancelsTheSignOutQuestion() {
        let app = launch("settings", script: Array(repeating: "down", count: 16).joined(separator: ",")
                         + ",up,up,up,up,accept,pause,back")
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

    /// Down to the last row of the cloud library and back up, a step at a
    /// time: after each step the selected game, its name and its frame lie
    /// whole between the navigation bar and the tab bar.
    @MainActor
    func testEveryRowOfTheLibraryIsWholeBetweenTheBars() {
        walk("cloud", steps: 7, rows: 6, shots: "cloud-portrait")
    }

    /// The same sideways through thirty games, where a row of covers is
    /// taller than the space between the bars unless the covers fit it.
    @MainActor
    func testEveryRowOfTheLibraryIsWholeBetweenTheBarsSideways() {
        walk("library", steps: 6, sideways: true, rows: 3, shots: "library-landscape")
    }

    /// The consoles sideways.
    @MainActor
    func testEveryConsoleIsWholeBetweenTheBarsSideways() {
        walk("consoles", steps: 2, sideways: true, rows: 2, shots: "consoles-landscape")
    }

    /// Presses Down `steps` times and Up as many through `-padKeys`, and
    /// after each move checks what is selected inside the scrolling content.
    @MainActor
    private func walk(_ fixture: String, steps: Int, sideways: Bool = false, rows: Int, shots: String,
                      file: StaticString = #filePath, line: UInt = #line) {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", fixture, "-padKeys"] + (sideways ? ["-uiLandscape"] : [])
        app.launch()
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 20), file: file, line: line)
        let window = app.windows.firstMatch.frame
        XCTAssertEqual(window.width > window.height, sideways, "not turned as asked: \(window)", file: file, line: line)
        var reached = Set<String>()
        let selected = app.scrollViews.descendants(matching: .any).matching(NSPredicate(format: "isSelected == true"))
        // The first key shows the selection; the simulator may drop the very
        // first key event, so press until one shows.
        for _ in 0..<3 where selected.count == 0 {
            app.typeKey(.downArrow, modifierFlags: [.control, .option])
            _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the selection shows")], timeout: 0.8)
        }
        let keys = Array(repeating: XCUIKeyboardKey.downArrow, count: steps) + Array(repeating: .upArrow, count: steps)
        for (step, key) in keys.enumerated() {
            app.typeKey(key, modifierFlags: [.control, .option])
            _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the scroll settles")], timeout: 0.8)
            XCTAssertGreaterThan(selected.count, 0, "nothing selected at step \(step)", file: file, line: line)
            guard selected.count > 0 else { return }
            let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            shot.name = "\(shots)-\(step)-\(selected.element(boundBy: 0).label)"
            shot.lifetime = .keepAlways
            add(shot)
            for element in selected.allElementsBoundByIndex {
                assertBetweenTheBars(element, app, step: step, file: file, line: line)
            }
            reached.insert(selected.element(boundBy: 0).label)
        }
        XCTAssertGreaterThanOrEqual(reached.count, rows, "the selection did not move through the rows: \(reached)",
                                    file: file, line: line)
    }

    /// The element and the selection frame around it (5 points outside it)
    /// lie whole below the navigation bar and above the tab bar.
    @MainActor
    private func assertBetweenTheBars(_ element: XCUIElement, _ app: XCUIApplication, step: Int,
                                      file: StaticString = #filePath, line: UInt = #line) {
        let top = app.navigationBars.firstMatch.frame.maxY
        let bottom = app.tabBars.firstMatch.frame.minY
        let frame = element.frame.insetBy(dx: -5, dy: -5)
        XCTAssertGreaterThanOrEqual(frame.minY, top - 1, "step \(step): \(element.label) under the navigation bar: \(frame) vs \(top)",
                                    file: file, line: line)
        XCTAssertLessThanOrEqual(frame.maxY, bottom + 1, "step \(step): \(element.label) under the tab bar: \(frame) vs \(bottom)",
                                 file: file, line: line)
    }

    /// The bar is see-through as in Apple's apps: what shows in it changes
    /// with the games scrolled under it.
    @MainActor
    func testTheGamesShowThroughTheNavigationBar() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "library", "-padKeys"]
        app.launch()
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 20))
        let bar = app.navigationBars.firstMatch
        func barPixels(after downs: Int, _ name: String) throws -> [UInt32] {
            for _ in 0..<downs { app.typeKey(.downArrow, modifierFlags: [.control, .option]) }
            _ = XCTWaiter().wait(for: [XCTestExpectation(description: "the scroll settles")], timeout: 1.5)
            let frame = bar.frame, width = app.windows.firstMatch.frame.width
            let points = stride(from: 0.05, through: 0.95, by: 0.05).map { CGPoint(x: width * $0, y: frame.maxY - 4) }
            let screenshot = XCUIScreen.main.screenshot()
            let shot = XCTAttachment(screenshot: screenshot)
            shot.name = name
            shot.lifetime = .keepAlways
            add(shot)
            return try Self.pixels(screenshot.image, points)
        }
        let first = try barPixels(after: 4, "see-through-bar-1")
        let second = try barPixels(after: 3, "see-through-bar-2")
        let changed = zip(first, second).filter { $0 != $1 }.count
        XCTAssertGreaterThan(changed, first.count / 4, "the bar does not show the games scrolling under it")
    }

    /// The RGB of `image` at `points` (in points), packed.
    private static func pixels(_ image: UIImage, _ points: [CGPoint]) throws -> [UInt32] {
        let cgImage = try XCTUnwrap(image.cgImage)
        let width = cgImage.width, height = cgImage.height
        var data = [UInt8](repeating: 0, count: width * height * 4)
        let context = try XCTUnwrap(CGContext(data: &data, width: width, height: height, bitsPerComponent: 8,
                                              bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
        let scale = CGFloat(width) / image.size.width
        return points.map { point in
            let x = min(Int(point.x * scale), width - 1), y = min(Int(point.y * scale), height - 1)
            let at = (y * width + x) * 4
            return UInt32(data[at]) << 16 | UInt32(data[at + 1]) << 8 | UInt32(data[at + 2])
        }
    }

    /// A pad with a long name: a compact mark that leaves the title centred
    /// and the bar's buttons alone; Settings names it in full.
    @MainActor
    func testALongControllerNameLeavesTheBarAlone() {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "pcpair", "-fakeController", "OhSnap MCON I Wireless Pro Controller"]
        app.launch()
        let bar = app.navigationBars["PC"]
        let badge = bar.descendants(matching: .any).matching(identifier: "controllerBadge").firstMatch
        XCTAssertTrue(badge.waitForExistence(timeout: 20), "no controller mark in the bar")
        XCTAssertLessThanOrEqual(badge.frame.width, 56, "the mark is not compact: \(badge.frame)")
        for other in [bar.staticTexts["PC"], bar.buttons["Add"]] where other.exists {
            XCTAssertFalse(badge.frame.intersects(other.frame), "the mark covers \(other): \(badge.frame) vs \(other.frame)")
            XCTAssertTrue(other.isHittable, "\(other) cannot be reached")
        }
        XCTAssertTrue(bar.buttons["Add"].exists, "the bar lost its Add button")
        XCTAssertTrue(badge.label.contains("OhSnap MCON I Wireless Pro Controller"), "the mark does not name the pad: \(badge.label)")
        app.tabBars.buttons["Settings"].tap()
        let named = app.descendants(matching: .any).matching(NSPredicate(
            format: "label CONTAINS 'OhSnap MCON I Wireless Pro Controller' AND identifier != 'controllerBadge'")).firstMatch
        XCTAssertTrue(named.waitForExistence(timeout: 10), "Settings does not name the pad in full")
    }

    @MainActor
    private func attachScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
