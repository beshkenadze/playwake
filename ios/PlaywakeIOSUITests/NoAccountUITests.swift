import XCTest

/// Launching without a Microsoft account: the PCs and Settings work, the
/// Xbox sections offer the sign-in.
final class NoAccountUITests: XCTestCase {
    private var state: URL!

    override func setUpWithError() throws {
        continueAfterFailure = false
        state = FileManager.default.temporaryDirectory.appendingPathComponent("no-account-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: state, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: state)
    }

    @MainActor
    private func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-stateDir", state.path]
        app.launch()
        return app
    }

    @MainActor
    func testWithoutSignInThePcTabWorksAndXboxOffersTheSignIn() {
        let app = launch()
        let openPcs = app.buttons["welcomeOpenPcs"]
        XCTAssertTrue(openPcs.waitForExistence(timeout: 20), "the welcome did not offer the PCs")
        XCTAssertTrue(app.buttons["Sign in with Microsoft"].exists)
        openPcs.tap()

        XCTAssertTrue(app.navigationBars["PC"].waitForExistence(timeout: 10), "the PC section did not open")
        XCTAssertFalse(app.buttons["xboxSignIn"].exists)

        app.tabBars.buttons["Consoles"].tap()
        XCTAssertTrue(app.buttons["xboxSignIn"].waitForExistence(timeout: 5), "Consoles did not offer the sign-in")
        app.tabBars.buttons["Cloud"].tap()
        XCTAssertTrue(app.buttons["xboxSignIn"].waitForExistence(timeout: 5), "Cloud did not offer the sign-in")

        app.tabBars.buttons["Settings"].tap()
        // The Xbox section sits below the shared settings; a list makes rows as they scroll in.
        let signIn = app.buttons["settingsSignIn"]
        for _ in 0..<4 where !signIn.waitForExistence(timeout: 2) { app.swipeUp() }
        XCTAssertTrue(signIn.exists, "Settings did not offer the sign-in")
        let account = NSPredicate(format: "label CONTAINS 'Not signed in' OR value CONTAINS 'Not signed in'")
        XCTAssertTrue(app.descendants(matching: .any).matching(account).firstMatch.exists,
                      "Settings did not say Microsoft is not signed in")
        XCTAssertFalse(app.buttons["Sign out of Microsoft"].exists)
        attachScreenshot("no-account-settings")
    }

    /// The PC stream has its own size: Auto is the simulator's screen, iPhone
    /// 17 Pro's 1206×2622 pixels, and 720p keeps its shape.
    @MainActor
    func testSettingsSizeThePcStreamForThisScreen() {
        let app = launch()
        let openPcs = app.buttons["welcomeOpenPcs"]
        XCTAssertTrue(openPcs.waitForExistence(timeout: 20), "the welcome did not offer the PCs")
        openPcs.tap()
        app.tabBars.buttons["Settings"].tap()

        let resolution = app.buttons["pcResolution"]
        for _ in 0..<5 where !resolution.isHittable { app.swipeUp() }
        XCTAssertTrue(resolution.isHittable, "Settings has no PC resolution")
        XCTAssertTrue(app.segmentedControls["pcFrameRate"].buttons["Auto"].exists)
        let mode = app.staticTexts["pcStreamMode"]
        func choose(_ height: String) {
            resolution.tap()
            // The menu's item, not a segment of the rows below of the same name.
            let segments = Set(app.segmentedControls.buttons.matching(identifier: height).allElementsBoundByIndex
                .map { NSCoder.string(for: $0.frame) })
            let options = app.buttons.matching(identifier: height)
            XCTAssertTrue(options.firstMatch.waitForExistence(timeout: 5), "the PC resolution menu has no \(height)")
            let option = options.allElementsBoundByIndex.first { !segments.contains(NSCoder.string(for: $0.frame)) }
            XCTAssertNotNil(option, "the PC resolution menu has no \(height)")
            option?.tap()
            // A list makes rows as they scroll in; the footer may be below.
            for _ in 0..<5 where !mode.exists { app.swipeUp() }
        }
        choose("Auto")
        XCTAssertTrue(mode.label.contains("Now 2624×1206 at"), mode.label)
        choose("720p")
        XCTAssertTrue(mode.label.contains("Now 1568×720 at"), mode.label)
        attachScreenshot("pc-stream-settings")
        choose("Auto")
    }

    /// A saved sign-in that cannot be read, with a paired PC: home at once,
    /// and the error only where Xbox is.
    @MainActor
    func testAnUnreadableSavedSignInDoesNotKeepAPairedPcAway() throws {
        try Data("{".utf8).write(to: state.appendingPathComponent("playwake-session.json"))
        let pcs = #"{"key":"","certificate":"","hosts":[{"id":"den","name":"Den","address":"192.0.2.1","certificate":""}]}"#
        try Data(pcs.utf8).write(to: state.appendingPathComponent("playwake-session.pc.json"))
        let app = launch()

        XCTAssertTrue(app.navigationBars["PC"].waitForExistence(timeout: 20), "home did not open on the PCs")
        XCTAssertFalse(app.buttons["welcomeOpenPcs"].exists)
        XCTAssertFalse(app.staticTexts["xboxError"].exists)

        app.tabBars.buttons["Consoles"].tap()
        let error = app.staticTexts["xboxError"]
        XCTAssertTrue(error.waitForExistence(timeout: 10), "Consoles did not say why Xbox is unavailable")
        XCTAssertEqual(error.label, "Could not read saved Microsoft sign-in")
        XCTAssertTrue(app.buttons["xboxSignIn"].exists)
        attachScreenshot("unreadable-sign-in")
    }

    @MainActor
    private func attachScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
