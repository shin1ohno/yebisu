import XCTest

// Installed entry flow; the board peer has no retained SSH authority.
extension SmokeQA {
    func testP15HostFileEntry() throws {
        continueAfterFailure = false
        var events: [[String: Any]] = []
        defer {
            if let data = try? JSONSerialization.data(withJSONObject: events, options: [.sortedKeys]) {
                let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
                attachment.name = "p15-entry-ui.json"
                attachment.lifetime = .keepAlways
                add(attachment)
            }
        }
        let alpha = "qa@alpha.p15-entry.invalid"
        let beta = "qa@beta.p15-entry.invalid"
        let pathA = "/tmp/a  b-c.toml"
        let pathB = "/tmp/b  c-d.toml"
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment["YEBISU_TERMINAL_QA"] = "1"
        app.launchEnvironment["YEBISU_BOARD_QA"] = "1"
        app.launchEnvironment["YEBISU_P15_ENTRY_QA"] = "1"
        app.launchEnvironment["YEBISU_P15_ENTRY_LATE_QA"] = "1"
        app.launchEnvironment["YEBISU_SMOKE_OBSERVE"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        func entry(_ state: QAState) -> [String: Any] { state.raw["host_settings_entry"] as? [String: Any] ?? [:] }
        func keep(_ name: String, _ state: QAState) { events.append(["name": name, "state": state.raw]) }
        func terminal(_ text: String) throws {
            let before = try qa.press(QAIds.terminalInput, what: "terminal focus before \(text)")
            qa.keyboardMayMove("terminal focus")
            app.typeText(text)
            let after = try qa.waitState("peer received \(text)", timeout: 15) { $0.peerInputs > before.peerInputs }
            keep(text, after)
        }
        func open(_ target: String) throws {
            try openSettingsSheet(qa)
            _ = try qa.press(QAIds.settingsPageTheme, what: "Appearance opened") { $0.string("settings_page") == "appearance" }
            let state = try qa.waitState("entry loaded for \(target)") { state in
                let e = entry(state)
                return e["target"] as? String == target && (e["io"] as? String == "saved" || (e["io"] as? String == "not-saved" && e["denied"] as? Bool == true))
            }
            keep("open-\(target)", state)
        }
        func typePath(_ path: String) throws {
            _ = try qa.press(QAIds.settingsHostFilePath, what: "path focused") { entry($0)["focus"] as? Bool == true }
            qa.keyboardMayMove("path focus")
            app.typeText(path)
            let state = try qa.waitState("exact path entered") { entry($0)["draft_path"] as? String == path }
            keep("typed", state)
        }
        func saveOff(_ path: String) throws {
            let state = try qa.press(QAIds.settingsHostFileSave, what: "unapproved path saved") {
                let e = entry($0)
                return e["io"] as? String == "saved" && e["saved_approval"] as? Bool == false && e["draft_path"] as? String == path
            }
            keep("save-off", state)
        }
        func close() throws { _ = try qa.press(QAIds.settingsClose, what: "settings closed") { $0.isNull("sheet") } }
        func switchHost(_ id: String, _ host: String) throws {
            let state = try qa.press(id, what: "host switched to \(host)") { $0.string("host") == host }
            keep("switch", state)
        }
        try waitTerminal(qa, "entry fixture connected") { $0.string("host") == alpha }
        try terminal("P15ENTRY-start")
        try open(alpha)
        var state = try qa.waitState("default approval off") { entry($0)["desired_approval"] as? Bool == false }
        keep("default-off", state)
        try typePath(pathA)
        try saveOff(pathA)
        state = try qa.press(QAIds.settingsHostFileApproval, what: "approval draft on") { entry($0)["desired_approval"] as? Bool == true }
        let count = entry(state)["read_intents"] as? Int ?? -1
        keep("approval-on", state)
        state = try qa.press(QAIds.settingsHostFileSave, what: "approved entry saved and explicit read attempted") {
            let e = entry($0)
            return e["io"] as? String == "saved" && e["saved_approval"] as? Bool == true && (e["read_intents"] as? Int ?? -1) == count + 1
        }
        keep("save-read", state)
        XCTAssertTrue((entry(state)["availability"] as? String ?? "").contains("Unavailable"))
        state = try qa.press(QAIds.settingsHostFileRead, what: "explicit read again") { (entry($0)["read_intents"] as? Int ?? -1) == count + 2 }
        keep("read-again", state)
        try close()
        state = try qa.waitState("retired callback refused") {
            let late = $0.raw["host_entry_late_callback"] as? [String: Any]
            return late?["result"] as? String == "refused"
        }
        keep("late-callback", state)
        try terminal("P15ENTRY-end")
        try switchHost(QAIds.sidebarHostEntryBeta, beta)
        try open(beta)
        try typePath(pathB)
        try saveOff(pathB)
        try close()
        try switchHost(QAIds.sidebarHostEntryAlpha, alpha)
        try open(alpha)
        state = try qa.waitState("saved approval restored without automatic read") {
            let e = entry($0)
            return e["desired_approval"] as? Bool == true && e["draft_path"] as? String == pathA && e["read_request"] is NSNull
        }
        keep("reopen-approved", state)
        _ = try qa.press(QAIds.settingsHostFilePath, what: "path focused for invalid edit") { entry($0)["focus"] as? Bool == true }
        qa.keyboardMayMove("invalid path edit")
        app.typeKey("a", modifierFlags: .command)
        app.typeText("relative")
        state = try qa.waitState("invalid path visible") { entry($0)["draft_path"] as? String == "relative" && entry($0)["valid"] as? Bool == false }
        keep("invalid-draft", state)
        try close()
        try open(alpha)
        state = try qa.waitState("invalid draft discarded") { entry($0)["draft_path"] as? String == pathA && entry($0)["desired_approval"] as? Bool == true }
        keep("invalid-discarded", state)
        try close()
        try leaveForeground(app, qa, "entry fixture background")
        app.activate()
        try requireState(app, [.runningForeground], "entry fixture foreground")
        try waitTerminal(qa, "entry fixture returned") { $0.string("host") == alpha }
        try open(alpha)
        state = try qa.waitState("return did not read") { (entry($0)["read_intents"] as? Int ?? -1) == count + 2 }
        keep("background-return", state)
        try close()
        app.terminate()
        app.launchEnvironment["YEBISU_P15_ENTRY_FAIL_OFF"] = "1"
        app.launch()
        try waitTerminal(qa, "relaunched entry fixture") { $0.string("host") == alpha }
        try open(alpha)
        state = try qa.press(QAIds.settingsHostFileApproval, what: "failed OFF reported") {
            let e = entry($0)
            return e["io"] as? String == "not-saved" && e["denied"] as? Bool == true
        }
        keep("failed-off", state)
        try close()
        try open(alpha)
        state = try qa.waitState("failed OFF remains denied") { entry($0)["denied"] as? Bool == true && entry($0)["desired_approval"] as? Bool == false }
        keep("failed-off-reopen", state)
        try close()
        app.terminate()
        app.launchEnvironment.removeValue(forKey: "YEBISU_P15_ENTRY_FAIL_OFF")
        app.launch()
        try waitTerminal(qa, "entry fixture after failure") { $0.string("host") == alpha }
        try open(alpha)
        state = try qa.waitState("persisted ON is accurately loaded without read") {
            let e = entry($0)
            return e["desired_approval"] as? Bool == true && (e["read_intents"] as? Int ?? -1) == 0
        }
        keep("failed-off-relaunch", state)
        state = try qa.press(QAIds.settingsHostFileApproval, what: "OFF durably saved") {
            let e = entry($0)
            return e["io"] as? String == "saved" && e["saved_approval"] as? Bool == false && e["denied"] as? Bool == false
        }
        keep("off-saved", state)
        try close()
        app.terminate()
        app.launchEnvironment["YEBISU_P15_ENTRY_DELAY_LOAD"] = "1"
        app.launch()
        try waitTerminal(qa, "entry fixture with delayed load") { $0.string("host") == alpha }
        try openSettingsSheet(qa)
        _ = try qa.press(QAIds.settingsPageTheme, what: "Appearance opened for early edit") { $0.string("settings_page") == "appearance" }
        _ = try qa.waitState("entry load is pending") { entry($0)["io"] as? String == "loading" }
        _ = try qa.press(QAIds.settingsHostFilePath, what: "path focused before load") { entry($0)["focus"] as? Bool == true }
        qa.keyboardMayMove("path focus before load")
        app.typeText("/tmp/early-draft")
        state = try qa.waitState("early draft survives load") { entry($0)["io"] as? String == "unsaved" && entry($0)["draft_path"] as? String == "/tmp/early-draft" }
        keep("early-edit", state)
        try close()
    }
}
