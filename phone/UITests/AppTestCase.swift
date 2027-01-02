import XCTest

/// Starts and closes the app for every test of this folder, and types into it.
///
/// On a busy Mac XCTest may not hear within its 60 seconds that an app it closed has
/// ended, and then fails whatever test comes next: "Failed to terminate <app>:<pid>",
/// class T-reap of docs/ci-simulator.md. In run 53131056719 the idle app had ended
/// after 6 seconds. That issue alone is taken here and answered by a longer wait for the
/// process to go, so that no test meets the app of the one before.
class AppTestCase: XCTestCase {
    private static let bundle = "com.shin1ohno.yebisu.phone"

    /// What XCTest records while it closes the app; nil at any other time.
    private var closing: [XCTIssue]?

    override func setUp() {
        continueAfterFailure = false
    }

    override func record(_ issue: XCTIssue) {
        if closing == nil { super.record(issue) } else { closing?.append(issue) }
    }

    /// Taps the field and types once it has the keyboard. The first keyboard of a
    /// Simulator took half a minute in run 53148860122: the cursor was in the field,
    /// and XCTest gave up after its third attempt.
    @MainActor
    func enter(_ text: String, into field: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        field.tap()
        let ready = XCTNSPredicateExpectation(predicate: NSPredicate(format: "hasKeyboardFocus == true"), object: field)
        let outcome = XCTWaiter().wait(for: [ready], timeout: 90)
        XCTAssertEqual(outcome, .completed, "No keyboard came for the field", file: file, line: line)
        field.typeText(text)
    }

    /// Starts the app anew.
    @MainActor
    func launch(_ app: XCUIApplication) {
        // XCTest would close it on its own, where nothing could wait longer.
        if app.state != .notRunning, app.state != .unknown { close(app) }
        app.launch()
    }

    /// Closes the app and returns when it has ended.
    @MainActor
    func close(_ app: XCUIApplication) {
        let start = Date()
        closing = []
        app.terminate()
        let issues = closing ?? []
        closing = nil
        let late = issues.filter { TerminateWait.isFailedTerminate($0.compactDescription) }
        for issue in issues where !TerminateWait.isFailedTerminate(issue.compactDescription) { record(issue) }
        if late.isEmpty { return }
        let pids = late.flatMap { TerminateWait.pids(in: $0.compactDescription, bundle: Self.bundle) }
        // The run loop goes on meanwhile: XCTest may still hear of the end.
        let outcome = TerminateWait.wait(sleep: { RunLoop.current.run(until: Date(timeIntervalSinceNow: $0)) }) {
            app.state != .notRunning || pids.contains(where: TerminateWait.processExists)
        }
        let seconds = String(format: "%.1f", Date().timeIntervalSince(start))
        switch outcome {
        case .ended: print("PHONE TERMINATE SLOW \(name) \(seconds)")
        case .neverEnded: XCTFail("PHONE TERMINATE NEVER ENDED (class T-reap): \(name), \(seconds) s, pids \(pids)")
        }
    }
}
