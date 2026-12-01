import XCTest

// Finger drag selection (Option A): real XCUITest touches over the terminal in explicit Select
// mode. touch-selection-check.py runs testTouchSelectionMatrix, stops the app and only then reads
// Documents/p4-peer.jsonl. Each case prints one `TOUCH_CASE <name> <json>` line built from qa.state
// (touch_selection: the production QA projection; touch_clipboard: the pasteboard read back after
// Copy); the checker judges those lines and the peer's receipts. Simulator touches do not prove
// physical finger feel, Pencil, trackpad or hardware keyboard behavior (AGENTS.md).
extension SmokeQA {
    private static let touchEnvironment = [
        "YEBISU_TERMINAL_QA": "1",
        "YEBISU_SMOKE_OBSERVE": "1",
        "YEBISU_QA_AX": "1",
        "YEBISU_SCROLL_QA": "1",
    ]
    private static let menuCopy = "qa.menu.copy"

    func testTouchSelectionProbe() throws {
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.touchEnvironment
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        try waitTerminal(qa, "the wire-peer terminal is connected")
        let before = try qa.waitState("touch probe baseline", timeout: 10) { $0.bool("connected") == true }
        let start = qa.element(QAIds.terminalInput).coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 80, dy: 0)))
        _ = try qa.waitState("touch drag reached terminal canvas", timeout: 10) {
            $0.count("touch_selection_probe") > before.count("touch_selection_probe")
        }
    }

    func testTouchSelectionRange() throws {
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.touchEnvironment
        app.launch()
        try waitTerminal(qa, "the wire-peer terminal is connected")
        try menuItem(qa, QAIds.menuSelectText, what: "Select is on") { $0.bool("selecting") == true }
        let terminal = qa.element(QAIds.terminalInput)
        // A fixed window offset selects the same cells with either keyboard state.
        let start = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
            .withOffset(CGVector(dx: 217, dy: 289.5))
        start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 120, dy: 40)),
                    withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        let selected = try qa.waitState("drag selected a range", timeout: 10) { state in
            guard let selection = state.raw["touch_selection"] as? [String: Any],
                  let anchor = selection["anchor"] as? [Int],
                  let end = selection["end"] as? [Int] else { return false }
            return anchor != end && selection["dragging"] as? Bool == false
        }
        print("TOUCH_SELECTION \(selected)")
        let selection = try XCTUnwrap(selected.raw["touch_selection"] as? [String: Any])
        // The quiet peer writes spaces on rows 13...15. On this 82-column
        // viewport [24,13]...[38,15] is 58 spaces, newline, 82 spaces,
        // newline, 39 spaces; this digest is of those exact 181 UTF-8 bytes.
        XCTAssertEqual(selection["anchor"] as? [Int], [24, 13])
        XCTAssertEqual(selection["end"] as? [Int], [38, 15])
        let expectedHash = "b7c0548587f308391697d4be84a03bcb0d930236d766ad4805cfa2d2cdeb188d"
        let expectedBytes = 181
        XCTAssertEqual(selection["sha256"] as? String, expectedHash)
        XCTAssertEqual(selection["bytes"] as? Int, expectedBytes)
        let before = selected.count("touch_copied")
        try menuItem(qa, Self.menuCopy, what: "the selection is copied") { $0.count("touch_copied") == before + 1 }
        let copied = try qa.waitState("pasteboard readback matches selection", timeout: 10) { state in
            guard let receipt = state.raw["touch_clipboard"] as? [String: Any] else { return false }
            return receipt["sha256"] as? String == expectedHash && receipt["bytes"] as? Int == expectedBytes
        }
        print("TOUCH_COPY \(copied)")
    }

    /// One `TOUCH_CASE` line: the QA projection, the pasteboard receipt and the counters.
    private func touchCase(_ name: String, _ state: QAState) {
        let record: [String: Any] = [
            "selection": state.raw["touch_selection"] ?? NSNull(),
            "clipboard": state.raw["touch_clipboard"] ?? NSNull(),
            "copied": state.count("touch_copied"),
            "claimed": state.count("touch_selection_claimed"),
            "peer_inputs": state.peerInputs,
            "selecting": state.bool("selecting") ?? NSNull(),
        ]
        let data = (try? JSONSerialization.data(withJSONObject: record, options: [.sortedKeys])) ?? Data()
        print("TOUCH_CASE \(name) \(String(decoding: data, as: UTF8.self))")
    }

    /// Waits for a claimed contact's finished range whose [column, row] ends fit `shape`.
    private func touchSettled(_ qa: QAAx, _ what: String, claimedAfter claimed: Int,
                              _ shape: @escaping ([Int], [Int]) -> Bool) throws -> QAState {
        try qa.waitState(what, timeout: 10) { state in
            guard state.count("touch_selection_claimed") > claimed,
                  let selection = state.raw["touch_selection"] as? [String: Any],
                  let anchor = selection["anchor"] as? [Int],
                  let end = selection["end"] as? [Int],
                  selection["dragging"] as? Bool == false,
                  selection["owned"] as? Bool == false else { return false }
            return shape(anchor, end)
        }
    }

    /// Copy through the overflow menu, then the pasteboard read back after it.
    private func touchCopy(_ qa: QAAx, _ name: String, after state: QAState) throws {
        let before = state.count("touch_copied")
        try menuItem(qa, Self.menuCopy, what: "\(name) is copied") { $0.count("touch_copied") == before + 1 }
        let copied = try qa.waitState("\(name) pasteboard readback", timeout: 10) {
            $0.count("touch_copied") == before + 1 && $0.raw["touch_clipboard"] is [String: Any]
        }
        touchCase(name + "-copy", copied)
    }

    /// Row-major order of two [column, row] cells.
    private static func earlier(_ a: [Int], _ b: [Int]) -> Bool { (a[1], a[0]) < (b[1], b[0]) }

    private func touchClaims(_ qa: QAAx, _ what: String) throws -> Int {
        try qa.waitState(what, timeout: 10) { _ in true }.count("touch_selection_claimed")
    }

    func testTouchSelectionMatrix() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.touchEnvironment
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        try waitTerminal(qa, "the wire-peer terminal is connected")
        let baseline = try qa.waitState("touch matrix baseline", timeout: 10) { _ in true }
        touchCase("baseline", baseline)
        try menuItem(qa, QAIds.menuSelectText, what: "Select is on") { $0.bool("selecting") == true }
        let terminal = qa.element(QAIds.terminalInput)
        let start = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0))
            .withOffset(CGVector(dx: 217, dy: 289.5))
        let finish = start.withOffset(CGVector(dx: 120, dy: 40))

        // forward: down and right across three rows.
        var claimed = try touchClaims(qa, "before forward")
        start.press(forDuration: 0.05, thenDragTo: finish, withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        let forward = try touchSettled(qa, "forward drag selected", claimedAfter: claimed) { Self.earlier($0, $1) }
        touchCase("forward", forward)
        try touchCopy(qa, "forward", after: forward)

        // reverse: the same cells, from the far end back to the start.
        claimed = try touchClaims(qa, "before reverse")
        finish.press(forDuration: 0.05, thenDragTo: start, withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        let reverse = try touchSettled(qa, "reverse drag selected", claimedAfter: claimed) { Self.earlier($1, $0) }
        touchCase("reverse", reverse)
        try touchCopy(qa, "reverse", after: reverse)

        // hold: a stationary finger past the long-press time selects one cell.
        claimed = try touchClaims(qa, "before hold")
        start.press(forDuration: 1.0)
        let hold = try touchSettled(qa, "hold selected one cell", claimedAfter: claimed) { $0 == $1 }
        touchCase("hold", hold)

        // Select off; typing and a pan reach the peer again. Markers a and b split its log.
        // Hardware keys go to the text responder whether or not a software keyboard shows.
        let off = try menuItem(qa, QAIds.menuSelectText, what: "Select is off") { $0.bool("selecting") == false }
        touchCase("select-off", off)
        try qa.press(QAIds.terminalInput, effect: 10, what: "the terminal takes text") { state in
            (state.raw["input_mode"] as? [String: Any])?["text_first_responder"] as? Bool == true
        }
        app.typeKey("a", modifierFlags: [])
        let marked = try qa.waitState("marker a reached the peer", timeout: 10) { $0.peerInputs > off.peerInputs }
        let top = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.15))
        top.press(forDuration: 0.05, thenDragTo: top.withOffset(CGVector(dx: 0, dy: 300)),
                  withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        sleep(3)
        app.typeKey("b", modifierFlags: [])
        let after = try qa.waitState("marker b reached the peer", timeout: 10) { $0.peerInputs > marked.peerInputs + 1 }
        touchCase("after-pan", after)
        XCTAssertEqual(app.state, .runningForeground)
    }
}
