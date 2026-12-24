import XCTest

/// Pilot (never merged): repeats the step that stalls and prints one line per cycle for run.py.
final class IdlePilotQA: XCTestCase {
    private var app: XCUIApplication!
    private var qa: QAAx!
    private let environment = ProcessInfo.processInfo.environment
    /// XCTest's own failures (classes L and T-reap on a slow host): counted here, never the end of a block.
    private var issues: [String] = []

    override func record(_ issue: XCTIssue) {
        issues.append(issue.compactDescription)
        report(["kind": "issue", "text": String(issue.compactDescription.prefix(200))])
    }

    private enum PilotError: Error { case launch }

    private func endApp() {
        let before = issues.count
        app.terminate()
        let pids = issues[before...].flatMap { TerminateWait.pids(in: $0, bundle: "com.shin1ohno.yebisu") }
        guard !pids.isEmpty else { return }
        _ = TerminateWait.wait { self.app.state != .notRunning || pids.contains(where: TerminateWait.processExists) }
    }

    /// The step that stalled L61 in 4 of 13 runs: a secondary click opens the edit menu, Escape is a
    /// hardware key, the software keyboard rises again, and a tap at the top edge closes the menu.
    func testCycles() throws {
        continueAfterFailure = true
        let variant = environment["IDLE_PILOT_VARIANT"] ?? "baseline"
        let guarded = variant.hasSuffix("runner")
        if guarded {
            let missing = QAIdleGuard.missing
            print("PILOT GUARD \(missing ?? "installed")")
            if missing != nil { return }
        }
        let seconds = Double(environment["IDLE_PILOT_SECONDS"] ?? "") ?? 120
        var end = Date().addingTimeInterval(seconds + 90)
        var launches = 0, failures = 0
        while Date() < end, failures < 4 {
            launches += 1
            let took: Double
            do { took = try launch() } catch {
                failures += 1
                report(["kind": "launch-failed", "launch": launches, "error": "\(error)"])
                continue
            }
            if launches - failures == 1 { end = Date().addingTimeInterval(seconds) }
            report(["kind": "launch", "launch": launches, "took": took, "stalled": took >= 50])
            for number in 1...4 where Date() < end {
                let result = runCycle(launches, number, stopWhenStalled: !guarded)
                report(result)
                if result["stalled"] as? Bool == true, !guarded { break }
            }
            endApp()
        }
        report(["kind": "done", "launches": launches, "failures": failures])
    }

    private func timed(_ action: () -> Void) -> Double {
        let start = Date()
        action()
        return (Date().timeIntervalSince(start) * 1000).rounded() / 1000
    }

    /// One cycle. A stalled event takes two minutes, so without the guard the cycle ends at the first one.
    private func runCycle(_ launch: Int, _ number: Int, stopWhenStalled: Bool) -> [String: Any] {
        guard let state = qa.read(), let terminal = state.windowFrame(QAIds.terminalInput) else {
            return ["kind": "cycle", "launch": launch, "cycle": number, "error": "no terminal frame", "stalled": false]
        }
        let point = CGPoint(x: terminal.midX, y: terminal.minY + min(terminal.height, 900) * 0.4)
        let before = issues.count
        var clicks: [Double] = [], shown = false
        var fields: [String: Any] = ["kind": "cycle", "launch": launch, "cycle": number, "pid": state.launch, "keyboard": state.keyboard]
        let stalled = { (seconds: Double) -> Bool in seconds >= 50 }
        while clicks.count < 2, !shown {
            clicks.append(timed { coordinate(point).rightClick() })
            fields["clicks"] = clicks
            if stopWhenStalled, stalled(clicks[clicks.count - 1]) {
                return fields.merging(["at": "click", "stalled": true]) { $1 }
            }
            shown = pasteMenu.waitForExistence(timeout: 5)
        }
        fields["menu"] = shown
        let escape = timed { app.typeKey(XCUIKeyboardKey.escape, modifierFlags: []) }
        fields["escape"] = escape
        if stopWhenStalled, stalled(escape) { return fields.merging(["at": "escape", "stalled": true]) { $1 } }
        fields["escape_closed"] = pasteMenu.waitForNonExistence(timeout: 3)
        let tap = timed { coordinate(CGPoint(x: point.x, y: 4)).tap() }
        fields["tap"] = tap
        if stopWhenStalled, stalled(tap) { return fields.merging(["at": "tap", "stalled": true]) { $1 } }
        fields["tap_closed"] = pasteMenu.waitForNonExistence(timeout: 3)
        let long = ([escape, tap] + clicks).max() ?? 0
        fields["keyboard_after"] = qa.read()?.keyboard ?? -1
        fields["stalled"] = stalled(long)
        fields["issues"] = issues.count - before
        return fields
    }

    private func launch() throws -> Double {
        app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        endApp()
        for name in ["YEBISU_TERMINAL_QA", "YEBISU_BOARD_QA", "YEBISU_SMOKE_OBSERVE", "YEBISU_QA_AX", "YEBISU_QA_AX_FRAMES"] {
            app.launchEnvironment[name] = "1"
        }
        if let mode = environment["IDLE_PILOT_MODE"], !mode.isEmpty {
            app.launchEnvironment["YEBISU_IDLE_PILOT_MODE"] = mode
            app.launchEnvironment["YEBISU_IDLE_PILOT_DYLIB"] = environment["IDLE_PILOT_DYLIB"] ?? ""
        }
        XCUIDevice.shared.orientation = .portrait
        let before = issues.count
        let took = timed { app.launch() }
        guard issues.count == before else { throw PilotError.launch }
        qa = QAAx(app, useWindowFrames: true)
        try qa.waitState("the qa-alpha terminal is connected", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && $0.isNull("sheet")
                && $0.string("host") == "qa-alpha" && $0.active && $0.windowFrame(QAIds.terminalInput) != nil
        }
        try qa.waitState("terminal input ready", timeout: 30) { $0.string("input_pane") != nil }
        return took
    }

    private func coordinate(_ point: CGPoint) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: point.x, dy: point.y))
    }

    private var pasteMenu: XCUIElement {
        let type = NSPredicate(format: "elementType == %d OR elementType == %d",
                               Int(XCUIElement.ElementType.menuItem.rawValue), Int(XCUIElement.ElementType.button.rawValue))
        let paste = NSPredicate(format: "label == %@ AND identifier != %@", "Paste", "assistantPaste:forEvent:")
        return app.descendants(matching: .any).matching(NSCompoundPredicate(andPredicateWithSubpredicates: [type, paste])).firstMatch
    }

    private func report(_ fields: [String: Any]) {
        if let data = try? JSONSerialization.data(withJSONObject: fields, options: [.sortedKeys]),
           let line = String(data: data, encoding: .utf8) {
            print("PILOT \(line)")
        }
    }
}
