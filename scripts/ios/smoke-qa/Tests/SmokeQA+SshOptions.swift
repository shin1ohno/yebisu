import XCTest

// U1 (docs/ssh-options.md C1.8): the SSH options field of the Add host and Edit host sheets.
// Every press is by QA identifier (AGENTS.md:18); results are read from qa.state (`options`,
// `jumps`, `alias`, `step`, `compared`) and from the labels of the summary and jump-line marks.
// testSshOptionsField (YT-11) runs in CI (scripts/ios/p9-check.py) outside the P0 smoke mode:
// YEBISU_SSH_OPTIONS_QA gives the sheet's route check the fixture hosts qa@qa-alpha.invalid and
// sh1@pro-dev.home.local (which the plan calls pro-dev); nothing is saved. testJumpLine (L5 d) and
// testJumpAliasDelete (L5 e) need the private sshds and the saved hosts
// scripts/ios/jump-check.py writes, and skip without them.
extension SmokeQA {
    /// The wire-peer terminal with the saved hosts jump-check.py wrote, as testForwardPort
    /// launches it, so the Hosts sheet is one press away.
    private func launchSavedHosts(_ app: XCUIApplication, _ qa: QAAx) throws {
        app.terminate()
        app.launchEnvironment = ["YEBISU_QA_AX": "1", "YEBISU_TERMINAL_QA": "1"]
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        try qa.waitState("the wire peer is connected", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true
        }
    }

    /// The app with the SSH options fixture, without YEBISU_SMOKE_OBSERVE: in that P0 smoke mode
    /// typed text goes to the P0 input, not to the Host field (input.rs `active_input`). With no
    /// host saved the first-run Add host sheet opens by itself; a saved host is dialled on the
    /// wire peer (YEBISU_TERMINAL_QA), and the Hosts sheet is one press away.
    private func launchOptionsFixture(_ app: XCUIApplication, _ qa: QAAx) throws {
        app.terminate()
        app.launchEnvironment = ["YEBISU_QA_AX": "1", "YEBISU_TERMINAL_QA": "1", "YEBISU_SSH_OPTIONS_QA": "1"]
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        let state = try qa.waitState("the first-run sheet or the connected wire peer", timeout: 60) {
            ($0.string("screen") == "first-run" && $0.string("sheet") != nil)
                || ($0.string("screen") == "terminal" && $0.bool("connected") == true)
        }
        print("SSH-OPTIONS launched: screen=\(state.string("screen") ?? "nil") sheet=\(state.string("sheet") ?? "nil")")
    }

    private func jumpEnvironment(_ name: String) throws -> String {
        let value = ProcessInfo.processInfo.environment[name] ?? ""
        try XCTSkipIf(value.isEmpty, "\(name) is set by scripts/ios/jump-check.py")
        return value
    }

    /// The Hosts sheet from the terminal's footer or rail (or already open).
    private func openHostsList(_ qa: QAAx) throws {
        if qa.read()?.string("sheet") == "hosts" {
            return
        }
        let hosts = qa.element(QAIds.footerHosts).exists ? QAIds.footerHosts : QAIds.railHosts
        try pressSettled(qa, hosts, movesKeyboard: true, what: "the Hosts sheet is open") {
            $0.string("sheet") == "hosts"
        }
    }

    /// The Add host sheet with an empty SSH options field: the first-run one when it is open.
    private func openAddHost(_ qa: QAAx) throws {
        if let state = qa.read(), state.string("sheet") == "add-host", state.string("step") == "address" {
            return
        }
        try openHostsList(qa)
        try pressSettled(qa, QAIds.hostsAdd, movesKeyboard: true, what: "the Add host sheet is open") {
            $0.string("sheet") == "add-host" && $0.string("step") == "address"
        }
    }

    /// Taps `field` and types `text` into it.
    private func typeInto(_ app: XCUIApplication, _ qa: QAAx, _ field: String, _ text: String) throws {
        let presses = qa.read()?.presses(field) ?? 0
        try qa.press(field, what: "\(field) took the tap") { $0.presses(field) > presses }
        qa.keyboardMayMove("\(field) takes the keyboard")
        try qa.settledKeyboard("\(field) focused")
        app.typeText(text)
    }

    private func options(_ qa: QAAx, _ what: String, _ expected: String) throws -> QAState {
        do {
            return try qa.waitState("options=\(expected) after \(what)", timeout: 15) {
                $0.string("options") == expected
            }
        } catch {
            print("SSH-OPTIONS \(what): qa.state \(qa.read()?.text ?? "nil"); summary '\(qa.element(QAIds.hostsOptionsSummary).label)'")
            throw error
        }
    }

    /// YT-11: each case is typed into the empty field of a new Add host sheet (a new launch, as
    /// the sheet has no QA id to close it) and read back as its code.
    func testSshOptionsField() throws {
        continueAfterFailure = false
        executionTimeAllowance = 600
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchOptionsFixture(app, qa)
        try openAddHost(qa)
        try typeInto(app, qa, QAIds.hostsHostField, "qa@target.invalid")
        let jump = "-J qa@qa-alpha.invalid"
        try typeInto(app, qa, QAIds.hostsOptionsField, jump)
        let routed = try qa.waitState("one jump through the fixture host", timeout: 15) {
            $0.string("options") == "ok" && $0.int("jumps") == 1 && $0.string("alias") == "none"
        }
        let summary = try qa.find(QAIds.hostsOptionsSummary).label
        print("SSH-OPTIONS summary '\(summary)' state \(routed.text)")
        XCTAssertEqual(summary, "Through qa@qa-alpha.invalid · key checked as target.invalid",
                       "the summary names the saved jump and the typed host's key name")
        let row = try qa.find(QAIds.hostsJumpLine0, timeout: 15)
        print("SSH-OPTIONS jump-line row '\(row.label)'")
        // Diagnostic only (run 49249347415 saw no change after 22 deletes): one delete key.
        app.typeKey(XCUIKeyboardKey.delete.rawValue, modifierFlags: [])
        let deleted = try? qa.waitState("one delete edits the field", timeout: 5) { $0.string("options") != "ok" }
        print("SSH-OPTIONS one delete -> options=\(deleted?.string("options") ?? "unchanged")")
        for (text, code) in [
            ("-J pro-dev", "error:hop-not-target"),
            ("-i x", "error:identity-file"),
            ("-o ProxyCommand=x", "error:command"),
        ] {
            try launchOptionsFixture(app, qa)
            try openAddHost(qa)
            try typeInto(app, qa, QAIds.hostsOptionsField, text)
            let state = try options(qa, "typing '\(text)'", code)
            XCTAssertEqual(state.int("jumps"), 0, "a refused text has no route")
            XCTAssertEqual(state.string("step"), "address")
            print("SSH-OPTIONS '\(text)' -> \(code)")
        }
    }

    /// L5 (d): prints the line the app shows for the jump of the saved routed host forward-qa
    /// (jump-check.py's phase "line"), as testForwardKeyLine prints the key line.
    func testJumpLine() throws {
        continueAfterFailure = false
        _ = try jumpEnvironment("JUMP_QA_TARGET")
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchSavedHosts(app, qa)
        try openHostsList(qa)
        try qa.press(QAIds.hostsEditForwardQA, what: "the Edit host sheet is open") {
            $0.string("sheet") == "add-host" && $0.int("jumps") == 1
        }
        let row = try qa.find(QAIds.hostsJumpLine0, timeout: 30)
        // The row's label is its title until the worker made the line from the device key.
        let made = expectation(for: NSPredicate(format: "label BEGINSWITH 'restrict,'"), evaluatedWith: row)
        wait(for: [made], timeout: 60)
        XCTAssertTrue(row.label.hasPrefix("restrict,"), "no jump line: '\(row.label)'")
        print("JUMP-LINE \(row.label)")
    }

    /// L5 (e), B1: the saved host forward-qa (direct, trusted: jump-check.py seeds "direct")
    /// is moved to an alias with Trust, then deleted and added again: its old key must be
    /// forgotten, so the new scan asks for Trust again instead of signing in.
    func testJumpAliasDelete() throws {
        continueAfterFailure = false
        executionTimeAllowance = 600
        let target = try jumpEnvironment("JUMP_QA_TARGET")
        let alias = try jumpEnvironment("JUMP_QA_ALIAS")
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchSavedHosts(app, qa)
        try openHostsList(qa)
        try qa.press(QAIds.hostsEditForwardQA, what: "the Edit host sheet is open") {
            $0.string("sheet") == "add-host" && $0.string("step") == "address"
        }
        try typeInto(app, qa, QAIds.hostsOptionsField, "-o HostKeyAlias=\(alias)")
        _ = try qa.waitState("the alias is typed", timeout: 15) {
            $0.string("options") == "ok" && $0.string("alias") == "set"
        }
        try qa.hideKeyboard("before Scan")
        try qa.press(QAIds.hostsScan, effect: 60, what: "the alias has no key yet: Trust") {
            $0.string("step") == "trust"
        }
        try qa.press(QAIds.hostsTrust, effect: 60, what: "Trust saved the alias") {
            $0.string("step") == "sign-in"
        }
        print("JUMP-E alias trusted")
        try qa.press(QAIds.hostsEditDelete, what: "the delete confirmation") { _ in
            qa.element(QAIds.hostsDeleteConfirm).exists
        }
        // The Edit sheet closes at once; the list, or the first-run Add host sheet, follows.
        try qa.press(QAIds.hostsDeleteConfirm, effect: 60, what: "the Edit host sheet closed") {
            $0.string("step") != "sign-in"
        }
        print("JUMP-E deleted")
        try openAddHost(qa)
        try typeInto(app, qa, QAIds.hostsHostField, target)
        try qa.hideKeyboard("before the second Scan")
        let state = try qa.press(QAIds.hostsScan, effect: 60, what: "the scan answered") {
            $0.string("step") == "trust" || $0.string("step") == "sign-in"
        }
        print("JUMP-E step=\(state.string("step") ?? "nil")")
        XCTAssertEqual(state.string("step"), "trust", "the old key was not forgotten (B1)")
    }
}
