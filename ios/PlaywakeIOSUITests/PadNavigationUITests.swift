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

    /// A PC library with a game running: the game is on a shelf of its own
    /// above all the games and not among them. Up from the first row goes to
    /// the shelf, Up from the shelf to the PCs to pair above it.
    @MainActor
    func testTheRunningGameHasAShelfAboveAllTheGames() {
        walkShelf(sideways: false, shots: "shelf-portrait")
    }

    /// The same sideways.
    @MainActor
    func testTheRunningGameHasAShelfAboveAllTheGamesSideways() {
        walkShelf(sideways: true, shots: "shelf-landscape")
    }

    @MainActor
    private func walkShelf(sideways: Bool, shots: String, file: StaticString = #filePath, line: UInt = #line) {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "pclibrary", "-padKeys"] + (sideways ? ["-uiLandscape"] : [])
        app.launch()
        XCTAssertTrue(app.staticTexts["Running on PC"].waitForExistence(timeout: 20), "no shelf for the running game",
                      file: file, line: line)
        XCTAssertTrue(app.staticTexts["All games"].exists, file: file, line: line)
        XCTAssertTrue(app.staticTexts["● Running"].exists, file: file, line: line)
        // The first two by name; the running one would come first.
        XCTAssertTrue(tile("Ash Garden", in: app).exists, file: file, line: line)
        XCTAssertFalse(tile("Amber Coast", in: app).exists, "the running game is also among all the games",
                       file: file, line: line)
        let pair = app.buttons["Pair Living Room PC"], resume = app.buttons["Resume"], quit = app.buttons["Quit"]
        // The first press that arrives shows the selection on the first item.
        for _ in 0..<3 where !pair.isSelected {
            app.typeKey(.downArrow, modifierFlags: [.control, .option])
            _ = waitFor("isSelected == true", pair, timeout: 2)
        }
        XCTAssertTrue(pair.isSelected, "the selection did not start on the PC to pair", file: file, line: line)
        let steps: [(XCUIKeyboardKey, XCUIElement, String)] = [
            (.downArrow, resume, "Down from the PCs did not reach the shelf"),
            (.downArrow, tile("Ash Garden", in: app), "Down from the shelf did not reach all the games"),
            (.upArrow, resume, "Up from the first row did not reach the shelf"),
            (.rightArrow, quit, "Right on the shelf did not reach Quit"),
            (.upArrow, pair, "Up from the shelf did not reach the PCs above it"),
            (.downArrow, resume, "Down from the PCs did not reach the shelf again"),
            (.downArrow, tile("Ash Garden", in: app), "Down from the shelf did not reach all the games again"),
            (.rightArrow, tile("Basalt Run", in: app), "Right in the first row did not reach the second game"),
            // Quit ends the game: only a step aside reaches it, never Up from another column.
            (.upArrow, resume, "Up from the second column did not reach Resume"),
            (.rightArrow, quit, "Right on the shelf did not reach Quit again"),
        ]
        let cover = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'shelfCover:'")).firstMatch
        for (index, (key, element, failure)) in steps.enumerated() {
            app.typeKey(key, modifierFlags: [.control, .option])
            XCTAssertTrue(waitFor("isSelected == true", element, timeout: 5), failure, file: file, line: line)
            if element == resume || element == quit {
                // The whole running game shows with its buttons, between the bars.
                _ = XCTWaiter().wait(for: [XCTestExpectation(description: "settles")], timeout: 0.6)
                let top = app.navigationBars.firstMatch.frame.maxY, bottom = app.tabBars.firstMatch.frame.minY
                XCTAssertGreaterThanOrEqual(cover.frame.minY, top, "step \(index): the shelf's cover is under the navigation bar",
                                            file: file, line: line)
                XCTAssertLessThanOrEqual(cover.frame.maxY, bottom, "step \(index): the shelf's cover is under the tab bar",
                                         file: file, line: line)
            }
            let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
            shot.name = "\(shots)-\(index)-\(element.label)"
            shot.lifetime = .keepAlways
            add(shot)
        }
    }

    /// Quit asks first; A there ends the game, and it goes back among all
    /// the games.
    @MainActor
    func testQuitEndsTheRunningGameOnceAsked() {
        let app = launch("pclibrary", script: "down,down,right,accept,pause,accept")
        let asked = app.alerts["Quit Amber Coast?"]
        XCTAssertTrue(asked.waitForExistence(timeout: 20), "Quit did not ask first")
        XCTAssertTrue(waitFor("exists == false", asked, timeout: 15), "A did not answer the question")
        XCTAssertTrue(waitFor("exists == false", app.staticTexts["Running on PC"], timeout: 10), "the game still runs")
        XCTAssertTrue(tile("Amber Coast", in: app).waitForExistence(timeout: 5), "the ended game is not among all the games")
    }

    /// A search lists every match together, the running game too.
    @MainActor
    func testASearchListsTheRunningGameWithTheOthers() {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "pclibrary"]
        app.launch()
        let field = app.searchFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 20))
        field.tap()
        field.typeText("Amb")
        XCTAssertTrue(tile("Amber Coast", in: app).waitForExistence(timeout: 10), "the search does not find the running game")
        XCTAssertFalse(app.staticTexts["Running on PC"].exists, "a search still shows the shelf")
        XCTAssertFalse(app.staticTexts["All games"].exists, "a search still shows the shelves")
    }

    /// A library tile: its label is the cover's monogram, if shown, and the name.
    @MainActor
    private func tile(_ name: String, in app: XCUIApplication) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label == %@ OR label ENDSWITH %@", name, ", \(name)")).firstMatch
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

    /// The PC's library, below its PCs to pair and the running game's shelf.
    @MainActor
    func testEveryRowOfThePcLibraryIsWholeBetweenTheBars() {
        walk("pclibrary", steps: 9, rows: 6, shots: "pc-portrait")
    }

    /// The same sideways.
    @MainActor
    func testEveryRowOfThePcLibraryIsWholeBetweenTheBarsSideways() {
        walk("pclibrary", steps: 6, sideways: true, rows: 4, shots: "pc-landscape")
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

    /// Moving the selection only recolours frames: every card keeps its
    /// size, and all of them keep their places (or move together when the
    /// grid scrolls).
    @MainActor
    func testTheSelectionMovesWithoutResizingAnyCard() throws {
        try keepSizes("cloud", sideways: false, shots: "sizes-portrait")
    }

    @MainActor
    func testTheSelectionMovesWithoutResizingAnyCardSideways() throws {
        try keepSizes("library", sideways: true, shots: "sizes-landscape")
    }

    @MainActor
    func testTheSelectionMovesWithoutResizingAnyConsole() throws {
        try keepSizes("consoles", sideways: true, shots: "sizes-consoles")
    }

    @MainActor
    private func keepSizes(_ fixture: String, sideways: Bool, shots: String,
                           file: StaticString = #filePath, line: UInt = #line) throws {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", fixture, "-padKeys"] + (sideways ? ["-uiLandscape"] : [])
        app.launch()
        XCTAssertTrue(app.tabBars.firstMatch.waitForExistence(timeout: 20), file: file, line: line)
        let cards = app.scrollViews.descendants(matching: .button)
        let consoles = app.scrollViews.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'console:'"))
        let selected = app.scrollViews.descendants(matching: .any).matching(NSPredicate(format: "isSelected == true"))
        func frames() -> [String: CGRect] {
            let pairs = cards.allElementsBoundByIndex.map { ($0.label, $0.frame) }
                + consoles.allElementsBoundByIndex.map { ($0.identifier, $0.frame) }
            return Dictionary(pairs, uniquingKeysWith: { first, _ in first })
        }
        func selectedKey() -> String {
            guard selected.count > 0 else { return "" }
            let element = selected.element(boundBy: 0)
            return element.identifier.isEmpty ? element.label : element.identifier
        }
        func settle() { _ = XCTWaiter().wait(for: [XCTestExpectation(description: "settles")], timeout: 0.8) }
        for _ in 0..<3 where selected.count == 0 {
            app.typeKey(.downArrow, modifierFlags: [.control, .option])
            settle()
        }
        let keys: [XCUIKeyboardKey] = [.rightArrow, .rightArrow, .downArrow, .leftArrow, .upArrow, .downArrow, .downArrow, .upArrow]
        // A point just left of the selected cover: its name starts at the
        // cover's left edge, 40 points under the cover's middle.
        let selectedCard = app.scrollViews.buttons.matching(NSPredicate(format: "isSelected == true")).firstMatch
        var checkedBeside = 0
        func besideCover() -> [CGPoint] {
            guard selectedCard.exists else { return [] }
            // The name is the last text: the first is the cover's monogram.
            let texts = selectedCard.staticTexts
            guard texts.count > 0 else { return [] }
            let name = texts.element(boundBy: texts.count - 1)
            let y = selectedCard.frame.midY
            return stride(from: 2.0, through: 6.0, by: 1.0).map { CGPoint(x: name.frame.minX - $0, y: y) }
        }
        // A point on the selected cover's own edge, where its frame is drawn.
        func onCover() -> CGPoint? {
            guard selectedCard.exists, selectedCard.staticTexts.count > 0 else { return nil }
            let name = selectedCard.staticTexts.element(boundBy: selectedCard.staticTexts.count - 1)
            return CGPoint(x: name.frame.minX + 1.5, y: selectedCard.frame.midY)
        }
        var moved = 0
        var before = frames()
        var beforeShot = XCUIScreen.main.screenshot()
        for (step, key) in keys.enumerated() {
            let left = besideCover()
            let was = selectedKey()
            app.typeKey(key, modifierFlags: [.control, .option])
            settle()
            let after = frames()
            let afterShot = XCUIScreen.main.screenshot()
            let entered = besideCover()
            if selectedKey() != was { moved += 1 }
            if let edge = onCover(), let colour = try Self.pixels(afterShot.image, [edge]).first {
                XCTAssertTrue(Self.close(colour, 0x8DDCB3, by: 40), "step \(step): the selected cover has no mint frame at \(edge)",
                              file: file, line: line)
            }
            for (name, screenshot) in [("before", beforeShot), ("after", afterShot)] {
                let shot = XCTAttachment(screenshot: screenshot)
                shot.name = "\(shots)-\(step)-\(name)"
                shot.lifetime = .keepAlways
                add(shot)
            }
            let shared = before.keys.filter { after[$0] != nil }
            XCTAssertFalse(shared.isEmpty, "no card on screen at step \(step)", file: file, line: line)
            // A scroll moves every card by the same amount; a resize does not.
            let moves = shared.compactMap { label in after[label].map { ($0.minX - before[label]!.minX, $0.minY - before[label]!.minY) } }
            let first = moves.first ?? (0, 0)
            XCTAssertEqual(first.0, 0, accuracy: 0.5, "step \(step): the cards moved sideways", file: file, line: line)
            for label in shared {
                guard let old = before[label], let new = after[label] else { continue }
                XCTAssertEqual(new.width, old.width, accuracy: 0.5, "step \(step): \(label) changed width \(old) -> \(new)", file: file, line: line)
                XCTAssertEqual(new.height, old.height, accuracy: 0.5, "step \(step): \(label) changed height \(old) -> \(new)", file: file, line: line)
                XCTAssertEqual(new.minX - old.minX, first.0, accuracy: 0.5, "step \(step): \(label) moved alone \(old) -> \(new)", file: file, line: line)
                XCTAssertEqual(new.minY - old.minY, first.1, accuracy: 0.5, "step \(step): \(label) moved alone \(old) -> \(new)", file: file, line: line)
            }
            // Without a scroll, nothing outside any card may change: the
            // selection frame is drawn inside the card.
            if abs(first.0) < 0.5, abs(first.1) < 0.5 {
                // Between the bars: their glass changes with what is under it.
                let window = app.windows.firstMatch.frame
                let room = CGRect(x: window.minX, y: app.navigationBars.firstMatch.frame.maxY, width: window.width,
                                  height: app.tabBars.firstMatch.frame.minY - app.navigationBars.firstMatch.frame.maxY)
                let points = shared.compactMap { after[$0] }.flatMap { frame in
                    [CGPoint(x: frame.midX, y: frame.minY - 3), CGPoint(x: frame.midX, y: frame.maxY + 3),
                     CGPoint(x: frame.minX - 3, y: frame.midY), CGPoint(x: frame.maxX + 3, y: frame.midY)]
                } + left + entered
                let checked = points.filter { room.insetBy(dx: 1, dy: 1).contains($0) }
                checkedBeside += (left + entered).filter { checked.contains($0) }.count
                let old = try Self.pixels(beforeShot.image, checked), new = try Self.pixels(afterShot.image, checked)
                let changed = zip(checked, zip(old, new)).filter { !Self.close($1.0, $1.1) }.map(\.0)
                XCTAssertTrue(changed.isEmpty, "step \(step): the selection drew outside its card at \(changed)", file: file, line: line)
            }
            before = after
            beforeShot = afterShot
        }
        if fixture != "consoles" {
            XCTAssertGreaterThan(checkedBeside, 0, "never looked beside a selected cover", file: file, line: line)
        }
        XCTAssertGreaterThanOrEqual(moved, 3, "the selection hardly moved", file: file, line: line)
    }

    /// Two packed RGB colours within `by` levels of each other.
    private static func close(_ a: UInt32, _ b: UInt32, by: Int = 10) -> Bool {
        (0..<3).allSatisfy { shift in
            abs(Int((a >> (shift * 8)) & 0xFF) - Int((b >> (shift * 8)) & 0xFF)) <= by
        }
    }

    /// On a mint button the selection frame is dark, not lost in the mint.
    @MainActor
    func testTheFrameShowsOnAMintButton() throws {
        let app = XCUIApplication()
        app.launchArguments = ["-uiFixture", "welcome", "-padKeys"]
        app.launch()
        let button = app.buttons["Sign in with Microsoft"]
        XCTAssertTrue(button.waitForExistence(timeout: 20))
        for _ in 0..<3 where !button.isSelected {
            app.typeKey(.downArrow, modifierFlags: [.control, .option])
            _ = XCTWaiter().wait(for: [XCTestExpectation(description: "settles")], timeout: 0.8)
        }
        XCTAssertTrue(button.isSelected)
        let frame = button.frame
        let screenshot = XCUIScreen.main.screenshot()
        let shot = XCTAttachment(screenshot: screenshot)
        shot.name = "mint-button-frame"
        shot.lifetime = .keepAlways
        add(shot)
        let colours = try Self.pixels(screenshot.image, [CGPoint(x: frame.minX + 1.5, y: frame.midY),
                                                         CGPoint(x: frame.midX, y: frame.minY + 1.5)])
        for colour in colours {
            XCTAssertFalse(Self.close(colour, 0x8DDCB3, by: 40), "the frame is lost in the mint: \(String(colour, radix: 16))")
        }
    }

    /// The element, with its selection frame drawn inside it, and 5 points
    /// of air lie whole below the navigation bar and above the tab bar.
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
        // A sideways screenshot keeps its pixels upright and says how to turn
        // them; draw it turned so points map to pixels.
        let format = UIGraphicsImageRendererFormat()
        format.scale = image.scale
        let upright = UIGraphicsImageRenderer(size: image.size, format: format).image { _ in image.draw(at: .zero) }
        let cgImage = try XCTUnwrap(upright.cgImage)
        let width = cgImage.width, height = cgImage.height
        var data = [UInt8](repeating: 0, count: width * height * 4)
        let context = try XCTUnwrap(CGContext(data: &data, width: width, height: height, bitsPerComponent: 8,
                                              bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
        let scale = CGFloat(width) / upright.size.width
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
