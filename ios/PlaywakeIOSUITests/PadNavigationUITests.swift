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
        let app = launch("settings", script: "down,down,accept")
        let stats = app.switches["Statistics overlay"]
        XCTAssertTrue(stats.waitForExistence(timeout: 20))
        let before = stats.value as? String
        XCTAssertTrue(waitFor("isSelected == true", stats), "the switch was not selected")
        XCTAssertTrue(waitFor(NSPredicate(format: "value != %@", before ?? ""), stats), "A did not flip the switch")
        attachScreenshot("pad-settings")
    }

    /// A on Sign out asks; B answers the question with Cancel.
    @MainActor
    func testBCancelsTheSignOutQuestion() {
        let app = launch("settings", script: Array(repeating: "down", count: 12).joined(separator: ",") + ",accept,pause,back")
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

    @MainActor
    private func attachScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
