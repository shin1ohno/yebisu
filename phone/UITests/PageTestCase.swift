import CryptoKit
import UIKit
import XCTest

/// What the tests of the pages share: a start with a sample scene, ways to find
/// things by the names in `QA`, and named screenshots.
///
/// The scenes never use a network, and their signer never asks for Face ID: no
/// test can pass that. What they show about a real host or a real person is
/// therefore nothing; they show that the pages work.
class PageTestCase: XCTestCase {
    /// Long enough for a busy runner, and for the 15 seconds after which an answer is
    /// given up.
    static let patience: TimeInterval = 30

    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func open(_ scene: String, _ more: [String] = [], landscape: Bool = false, dark: Bool = false) -> XCUIApplication {
        XCUIDevice.shared.appearance = dark ? .dark : .light
        XCUIDevice.shared.orientation = landscape ? .landscapeLeft : .portrait
        let app = XCUIApplication()
        app.launchArguments = ["-sample", scene, "-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP"] + more
        app.launch()
        return app
    }

    /// The identifier of a sample question, as `SampleWorld.id` makes it.
    static func question(_ name: String) -> String {
        let hash = SHA256.hash(data: Data("yebisu-bell sample \(name)".utf8))
        return QA.question(hash.prefix(16).map { String(format: "%02x", $0) }.joined())
    }

    /// Whatever kind of element carries this name.
    @MainActor
    func find(_ name: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any)[name].firstMatch
    }

    /// Waits for it and returns it.
    @MainActor
    @discardableResult
    func see(_ name: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let element = find(name, in: app)
        XCTAssertTrue(element.waitForExistence(timeout: Self.patience), "\(name) is missing", file: file, line: line)
        return element
    }

    /// Waits for something whose spoken text contains `text`.
    @MainActor
    func read(_ text: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let element = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
        XCTAssertTrue(element.waitForExistence(timeout: Self.patience), "\(text) is missing", file: file, line: line)
    }

    /// Waits until the place of the buttons says exactly this.
    @MainActor
    func expectStatus(_ text: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        let status = app.staticTexts.matching(NSPredicate(format: "identifier == %@ AND label == %@", QA.status, text)).firstMatch
        XCTAssertTrue(status.waitForExistence(timeout: Self.patience), "The page does not say \(text)", file: file, line: line)
    }

    @MainActor
    func expectEnabled(
        _ name: String, _ isEnabled: Bool = true, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line
    ) {
        let element = see(name, in: app, file: file, line: line)
        XCTAssertTrue(
            element.wait(for: \.isEnabled, toEqual: isEnabled, timeout: Self.patience), "\(name) is not \(isEnabled ? "on" : "off")",
            file: file, line: line
        )
    }

    /// Presses it as soon as it takes presses.
    @MainActor
    func press(_ name: String, in app: XCUIApplication, file: StaticString = #filePath, line: UInt = #line) {
        expectEnabled(name, in: app, file: file, line: line)
        find(name, in: app).tap()
    }

    /// Scrolls until it can be pressed. A list makes a row only when it comes near
    /// the screen, so before that the element does not even exist. `inside` is what
    /// to scroll; without it, whatever is in the middle of the screen.
    @MainActor
    @discardableResult
    func reach(
        _ name: String, in app: XCUIApplication, inside: XCUIElement? = nil, file: StaticString = #filePath, line: UInt = #line
    ) -> XCUIElement {
        let element = find(name, in: app)
        _ = element.waitForExistence(timeout: 5)
        // Slowly: a fling could carry it past the screen.
        for _ in 0..<12 where !(element.exists && element.isHittable) { (inside ?? app).swipeUp(velocity: .slow) }
        XCTAssertTrue(element.exists && element.isHittable, "\(name) cannot be reached", file: file, line: line)
        return element
    }

    /// The list of questions, also when a page stands beside it.
    @MainActor
    func list(of app: XCUIApplication) -> XCUIElement { app.collectionViews.firstMatch }

    /// Kept with the result of the test, also when it passes. The name carries the
    /// device, because the same tests run on an iPhone and an iPad.
    @MainActor
    func keepScreenshot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = "\(UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone")-\(name)"
        shot.lifetime = .keepAlways
        add(shot)
    }
}
