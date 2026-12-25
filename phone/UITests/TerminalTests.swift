import XCTest

/// The terminal and the changes against the sample hub. Its screen shows behind
/// the prompt what arrived there.
final class TerminalTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    private func launch(_ scene: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-sample", scene]
        app.launch()
        return app
    }

    @MainActor
    private func text(_ part: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", part)).firstMatch
    }

    @MainActor
    private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    @MainActor
    func testATerminalOpensReadOnly() {
        let app = launch("terminal")
        XCTAssertTrue(text("git push origin main", in: app).waitForExistence(timeout: 20))
        XCTAssertTrue(app.buttons["terminal.unlock"].waitForExistence(timeout: 5))
        XCTAssertFalse(app.buttons["terminal.key.1"].exists)
        XCTAssertFalse(app.textViews["terminal.text"].exists)
        XCTAssertTrue(app.buttons["terminal.question"].exists)
        keep(app, "terminal-locked")
    }

    @MainActor
    func testKeysAndTextArriveAfterTheProof() {
        let app = launch("terminal")
        let unlock = app.buttons["terminal.unlock"]
        XCTAssertTrue(unlock.waitForExistence(timeout: 20))
        XCTAssertTrue(unlock.wait(for: \.isEnabled, toEqual: true, timeout: 10))
        unlock.tap()

        let key = app.buttons["terminal.key.1"]
        XCTAssertTrue(key.waitForExistence(timeout: 10))
        XCTAssertTrue(key.wait(for: \.isEnabled, toEqual: true, timeout: 10))
        key.tap()
        XCTAssertTrue(text("❯ 1", in: app).waitForExistence(timeout: 10))

        let field = app.textViews["terminal.text"]
        field.tap()
        field.typeText("--ok")
        app.buttons["terminal.write"].tap()
        XCTAssertTrue(text("❯ 1--ok", in: app).waitForExistence(timeout: 10))
        keep(app, "terminal-open")

        app.buttons["terminal.lock"].tap()
        XCTAssertTrue(unlock.waitForExistence(timeout: 10))
        XCTAssertFalse(key.exists)
    }

    @MainActor
    func testAFileOfTheChangesShowsItsLines() {
        let app = launch("changes")
        let file = text("設定.rs", in: app)
        XCTAssertTrue(file.waitForExistence(timeout: 20))
        keep(app, "changes")
        file.tap()
        XCTAssertTrue(text("let limit = 25;", in: app).waitForExistence(timeout: 10))
        keep(app, "diff")
    }
}
