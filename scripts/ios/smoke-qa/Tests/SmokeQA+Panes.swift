import XCTest

// N panes (task 16e6b0658c0e4ea9): more than two Herdr 2 panes from the ... menu, every pane
// reachable and typed into, Zoom, a confirmed Close Pane, Resize mode's step and a reattach that
// keeps the tree. Every control is pressed by its QA identifier and every press is confirmed
// through qa.state; nothing is read off the screen.
extension SmokeQA {
    func testPanesCore() throws {
        continueAfterFailure = false
        executionTimeAllowance = 900
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment["YEBISU_CORE_QA"] = "1"
        app.launchEnvironment["YEBISU_SMOKE_OBSERVE"] = "1"
        app.launchEnvironment["YEBISU_INPUT_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launchEnvironment["YEBISU_QA_START_SELECTION"] = "double-tap"
        app.launch()
        try qa.waitState("the Herdr 2 terminal is connected with one pane", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && !$0.isNull("surface")
                && $0.corePanes == 1
        }
        try qa.settledKeyboard("panes start")
        // Two panes. With the sidebar as the rail (Command-B) the column holds two panes side by
        // side, and a step of Resize mode moves the line between them; an 11-inch portrait
        // column with the full sidebar draws them one at a time (Option C).
        let two = try menuItem(qa, QAIds.menuSplit, what: "two panes") { $0.corePanes == 2 }
        print("PANES two panes with the sidebar: single=\(String(describing: two.coreSingle))")
        try sidebar(app, qa, rail: true)
        let tiled = try? qa.waitState("two panes tiled beside the rail", timeout: 10) {
            $0.corePanes == 2 && $0.coreSingle == false
        }
        if let tiled, let before = tiled.coreRects {
            try menuItem(qa, QAIds.menuResizePanes, what: "Resize mode") { $0.corePanes == 2 }
            let moved = try qa.press(QAIds.resizeLeft, timeout: 10, what: "the line moved") {
                $0.corePanes == 2 && $0.coreRects != nil && $0.coreRects! != before
            }
            try qa.press(QAIds.resizeDone)
            print("PANES resize step moved the line: \(before) -> \(String(describing: moved.coreRects))")
        } else {
            print("PANES two panes stayed one at a time beside the rail; Resize mode not exercised here")
        }
        // The full sidebar again, as every other test expects it (the choice persists).
        try sidebar(app, qa, rail: false)
        // The split past two that the old build refused: right of pane 2, then pane 2 split down.
        try menuItem(qa, QAIds.menuSplit, what: "three panes") { $0.corePanes == 3 && $0.coreActive == 2 }
        try menuItem(qa, QAIds.menuPane2, what: "pane 2 focused") { $0.coreActive == 1 }
        let four = try menuItem(qa, QAIds.menuSplitDown, what: "four panes, the middle one split down") {
            $0.corePanes == 4 && $0.coreActive == 2 && $0.coreNested
        }
        print("PANES four panes: single=\(String(describing: four.coreSingle)) tree=\(String(describing: four.coreTree))")
        XCTAssertEqual(Set((0..<4).compactMap { four.coreTerminal($0) }).count, 4, "four terminals: \(four)")
        // Every pane past the second is reachable from the menu and takes input.
        let pane4 = try menuItem(qa, QAIds.menuPane4, what: "pane 4 focused") {
            $0.coreActive == 3 && $0.string("pane") == $0.coreTerminal(3)
        }
        try typeIntoTerminal(app, qa, "PN-pane4\n")
        try qa.settledKeyboard("pane 4 input")
        try menuItem(qa, QAIds.menuPane3, what: "pane 3 focused") {
            $0.coreActive == 2 && $0.string("pane") == $0.coreTerminal(2)
        }
        try typeIntoTerminal(app, qa, "PN-pane3\n")
        try qa.settledKeyboard("pane 3 input")
        // Zoom draws the focused pane alone and keeps every pane; Unzoom brings the tree back.
        try menuItem(qa, QAIds.menuZoomPane, what: "zoomed") {
            $0.coreZoomed == true && $0.coreSingle == true && $0.corePanes == 4
        }
        try menuItem(qa, QAIds.menuZoomPane, what: "unzoomed") { $0.coreZoomed == false && $0.corePanes == 4 }
        save("panes-four")
        // Close Pane sits at y=889..937 behind the docked keyboard on 11-inch portrait once the
        // overflow menu holds four panes and Command palette; lower the keyboard before opening it.
        try qa.hideKeyboard("close pane menu")
        // Close Pane asks; Cancel ends nothing, Close ends the focused pane only.
        try menuItem(qa, QAIds.menuClosePane, what: "Close Pane asks") { $0.corePanes == 4 }
        try qa.press(QAIds.paneCloseCancel, what: "nothing closed") { $0.corePanes == 4 }
        try menuItem(qa, QAIds.menuClosePane, what: "Close Pane asks again") { $0.corePanes == 4 }
        let three = try qa.press(QAIds.paneCloseConfirm, timeout: 10, what: "pane 3 closed") {
            $0.corePanes == 3
        }
        XCTAssertNotNil(three.coreTerminal(2), "\(three)")
        XCTAssertFalse((0..<3).contains { three.coreTerminal($0) == four.coreTerminal(2) },
                       "the closed pane is gone: \(three)")
        XCTAssertTrue((0..<3).contains { three.coreTerminal($0) == pane4.coreTerminal(3) },
                      "pane 4 survives: \(three)")
        // A reattach keeps the three panes and their terminals.
        try menuItem(qa, QAIds.menuDetach, what: "the core detached") { $0.bool("connected") == false }
        try qa.press(QAIds.statusReconnect, timeout: 30, what: "the core reattached with three panes") {
            $0.bool("connected") == true && $0.corePanes == 3 && $0.coreTerminal(0) == three.coreTerminal(0)
                && $0.coreTerminal(2) == three.coreTerminal(2)
        }
        try menuItem(qa, QAIds.menuNextPane, what: "next pane") { $0.bool("connected") == true && $0.corePanes == 3 }
        save("panes-reattached")
        XCTAssertEqual(app.state, .runningForeground)
        try qa.hideKeyboard("panes end")
    }

    /// The terminal's left edge in window points: past the full sidebar, or just past the rail.
    func terminalLeft(_ state: QAState) -> Double? {
        ((state.raw["key_bar"] as? [String: Any])?["terminal"] as? [NSNumber])?.first?.doubleValue
    }

    /// Puts the sidebar in the rail (its Collapse button) or back to full (the rail's Expand
    /// button), unless it already is; judged by the terminal's left edge.
    func sidebar(_ app: XCUIApplication, _ qa: QAAx, rail: Bool) throws {
        let now = try qa.waitState("the terminal's frame is known") { self.terminalLeft($0) != nil }
        guard let left = terminalLeft(now), (left < 200) != rail else { return }
        // The rail's Expand sits at the window's bottom, under a software keyboard.
        try qa.hideKeyboard("the sidebar's buttons")
        try qa.press(rail ? QAIds.sidebarCollapse : QAIds.railExpand, timeout: 10,
                     what: rail ? "the sidebar is the rail" : "the full sidebar is back") {
            self.terminalLeft($0).map { ($0 < 200) == rail } ?? false
        }
    }
}
