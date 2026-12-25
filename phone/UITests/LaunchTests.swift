import XCTest

/// The app starts with every sample scene and stays alive. Part SCREENS adds the
/// tests of the pages and their screenshots.
final class LaunchTests: XCTestCase {
    /// The names of `SampleScene` in BellKit, which a UI test cannot import.
    private static let scenes = [
        "list", "empty", "approval", "diff", "highrisk", "choice", "parts", "plan", "text", "closed", "offline", "pairing",
        "delivery", "terminal", "changes", "devices",
    ]

    override func setUp() {
        continueAfterFailure = false
    }

    @MainActor
    func testEverySceneStarts() {
        for scene in Self.scenes {
            let app = XCUIApplication()
            app.launchArguments = ["-sample", scene]
            app.launch()
            XCTAssertTrue(app.wait(for: .runningForeground, timeout: 20), scene)
            XCTAssertTrue(app.windows.firstMatch.waitForExistence(timeout: 10), scene)
            app.terminate()
        }
    }
}
