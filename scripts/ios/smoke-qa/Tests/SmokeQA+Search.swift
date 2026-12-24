import XCTest

// #138: the sidebar's search panel, driven for scripts/ios/search-check.py, which judges every step
// after the run from the app's `search-state` records and the wire peer's log. Controls are pressed
// by QA identifier and confirmed by `qa.state.search` (crates/yebisu/src/shell/search_qa.rs).
// `SEARCH_STEP <name> <unix time>` lines split the records by step; marker letters typed into the
// terminal after a close split the peer log.
extension SmokeQA {
    private static let searchEnvironment = [
        "YEBISU_TERMINAL_QA": "1",
        "YEBISU_SMOKE_OBSERVE": "1",
        "YEBISU_QA_AX": "1",
        "YEBISU_INPUT_QA": "1",
    ]

    private func searchStep(_ name: String) {
        print(String(format: "SEARCH_STEP %@ %.3f", name, Date().timeIntervalSince1970))
    }

    private func searchMark(_ name: String) {
        print(String(format: "SEARCH_MARK %@ %.3f", name, Date().timeIntervalSince1970))
    }

    private func search(_ state: QAState) -> [String: Any] {
        state.raw["search"] as? [String: Any] ?? [:]
    }

    /// The panel is open and its field has the cursor.
    private func searching(_ state: QAState) -> Bool {
        search(state)["open"] as? Bool == true && search(state)["field_cursor"] as? Bool == true
    }

    private func closed(_ state: QAState) -> Bool {
        search(state)["open"] as? Bool == false
    }

    private func openSearch(_ qa: QAAx, _ what: String) throws {
        try qa.press(QAIds.sidebarSearch, effect: 10, what: "\(what): the panel is open") { self.searching($0) }
        print("SEARCH open \(what)")
    }

    private func cancelSearch(_ qa: QAAx, _ what: String) throws {
        try qa.press(QAIds.searchCancel, effect: 10, what: "\(what): Cancel closed the panel") { self.closed($0) }
    }

    /// Types into the terminal once the panel is closed.
    private func marker(_ app: XCUIApplication, _ letter: String) {
        app.typeText(letter)
        print("SEARCH marker \(letter)")
        sleep(1)
    }

    func testSidebarSearch() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.searchEnvironment
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        try waitTerminal(qa, "the wire-peer terminal is connected")
        try qa.press(QAIds.terminalInput, effect: 10, what: "the software keyboard is up") { $0.keyboardUp }
        try qa.settledKeyboard("search keyboard up")
        save("search-before")

        // T-S1: the magnifier opens the popover; its field has the cursor.
        searchStep("T-S1")
        try openSearch(qa, "T-S1")
        save("search-s1-open")
        // T-S2: typing goes to the field and narrows the filter.
        searchStep("T-S2")
        app.typeText("pro")
        try qa.waitState("the filter is what was typed") { self.search($0)["filter"] as? String == "pro" }
        save("search-s2-pro")
        // T-S3: Return closes it and keeps the filter; the banner shows; one key reaches the terminal.
        searchStep("T-S3")
        app.typeText("\n")
        try qa.waitState("Return closed the panel") { self.closed($0) }
        let banner = qa.element(QAIds.sidebarFilterClear).waitForExistence(timeout: 10)
        print("SEARCH banner exists=\(banner)")
        save("search-s3-closed")
        marker(app, "z")

        // T-S4: Cancel, then a tap outside the popover; both keep the filter.
        searchStep("T-S4")
        try openSearch(qa, "T-S4 cancel")
        try cancelSearch(qa, "T-S4")
        save("search-s4-cancel")
        try openSearch(qa, "T-S4 outside")
        // Over the terminal, right of the panel and above the software keyboard.
        app.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: app.frame.width - 200, dy: 200)).tap()
        try qa.waitState("a tap outside closed the panel") { self.closed($0) }
        save("search-s4-outside")
        marker(app, "w")

        // T-S5: Command-V pastes into the field; Command-B and Command-F do nothing while it is up.
        searchStep("T-S5")
        UIPasteboard.general.string = "searchpasteword"
        try openSearch(qa, "T-S5")
        app.typeKey("v", modifierFlags: .command)
        sleep(2)
        app.typeKey("b", modifierFlags: .command)
        sleep(1)
        app.typeKey("f", modifierFlags: .command)
        sleep(2)
        save("search-s5-paste")
        // "prosearchpasteword" matches nothing: the empty results' Clear filter empties the field
        // and the filter, so the next steps see every row.
        searchMark("clear")
        try qa.press(QAIds.searchClear, effect: 10, what: "the filter is clear") {
            self.searching($0) && self.search($0)["filter"] as? String == ""
        }
        save("search-s5-cleared")
        try cancelSearch(qa, "T-S5")

        // T-S6: a result row opens its space; the panel closes for it.
        searchStep("T-S6")
        try openSearch(qa, "T-S6")
        save("search-s6-open")
        try qa.press(QAIds.searchRowFirst, effect: 10, what: "the first result opened") { self.closed($0) }
        save("search-s6-selected")
        marker(app, "x")

        // T-S7: a composition in the terminal (the QA band's mark) goes to the terminal at open.
        searchStep("T-S7")
        try qa.press(QAIds.bandMark)
        try openSearch(qa, "T-S7")
        try cancelSearch(qa, "T-S7")
        marker(app, "v")

        // T-S8: background and foreground keep the cursor in the field; the keyboard's hide key
        // leaves the panel up, and a tap on the field takes more text.
        searchStep("T-S8")
        try openSearch(qa, "T-S8")
        XCUIDevice.shared.press(.home)
        sleep(3)
        app.activate()
        sleep(4)
        searchMark("foreground")
        save("search-s8-foreground")
        // The software keyboard's dismiss key sits at its bottom-right corner on iPad (its center
        // in the first run's screenshots).
        app.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: app.frame.width - 41, dy: app.frame.height - 64)).tap()
        sleep(3)
        save("search-s8-hide")
        searchMark("close")
        try qa.press(QAIds.searchField)
        app.typeText("s")
        try qa.waitState("the field takes text again") { self.search($0)["filter"] as? String == "s" }
        try cancelSearch(qa, "T-S8")
        marker(app, "u")
        searchStep("end")
        XCTAssertEqual(app.state, .runningForeground)
    }

    /// T-S9: with YEBISU_QA_SEARCH_COMPACT=1 the panel is a sheet, whatever the width.
    func testSidebarSearchCompact() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.searchEnvironment.merging(["YEBISU_QA_SEARCH_COMPACT": "1"]) { $1 }
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        try waitTerminal(qa, "the wire-peer terminal is connected")
        searchStep("T-S9")
        try openSearch(qa, "T-S9")
        save("search-s9-sheet")
        searchStep("end")
        XCTAssertEqual(app.state, .runningForeground)
    }
}
