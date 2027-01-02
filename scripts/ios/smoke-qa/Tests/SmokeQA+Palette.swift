import XCTest

extension SmokeQA {
    private func palette(_ state: QAState) -> [String: Any] {
        state.raw["palette"] as? [String: Any] ?? [:]
    }

    private func paintedPalette(_ state: QAState, host: String, style: String, requireSelection: Bool = true) -> Bool {
        let value = palette(state)
        guard value["open"] as? Bool == true,
              value["host_kind"] as? String == host,
              value["shortcut_style"] as? String == style,
              let session = value["session"] as? Int,
              value["painted_session"] as? Int == session,
              value["field_focused"] as? Bool == true else { return false }
        let bounds = requireSelection ? ["panel_bounds", "field_bounds", "selected_bounds"] : ["panel_bounds", "field_bounds"]
        return bounds.allSatisfy { key in
            guard let rect = value[key] as? [Double], rect.count == 4 else { return false }
            return rect.allSatisfy(\.isFinite) && rect[2] > 0 && rect[3] > 0
        }
    }

    /// Return as the software keyboard sends it. XCUITest's `typeKey` never brings Return to the app
    /// (docs/ci-simulator.md, "Guided device session"), so a refused one proved nothing.
    private func typeReturn(_ app: XCUIApplication) {
        app.typeText(XCUIKeyboardKey.return.rawValue)
    }

    private func paletteScenario(core: Bool, prefix: Bool) throws {
        continueAfterFailure = false
        let host = core ? "herdr2" : "herdr1"
        let style = prefix ? "herdr-prefix" : "ipad"
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var events: [[String: Any]] = []
        defer {
            if let data = try? JSONSerialization.data(withJSONObject: events, options: [.sortedKeys]) {
                let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
                attachment.name = "palette-\(host)-\(style)-events.json"
                attachment.lifetime = .keepAlways
                add(attachment)
            }
        }
        app.terminate()
        app.launchEnvironment["YEBISU_PALETTE_QA"] = host
        app.launchEnvironment[core ? "YEBISU_CORE_QA" : "YEBISU_TERMINAL_QA"] = "1"
        // Opt-in idle diagnostic: "1" walks every layer ten times a second, "flag" reads only
        // XCTest's in-progress flag ten times a second, "flag1" once a second (animation_qa.rs).
        if let mode = ProcessInfo.processInfo.environment["PALETTE_ANIMATION_QA"], ["1", "flag", "flag1"].contains(mode) {
            app.launchEnvironment["YEBISU_PALETTE_ANIMATION_QA"] = mode
        }
        app.launchEnvironment["YEBISU_SMOKE_OBSERVE"] = "1"
        app.launchEnvironment["YEBISU_INPUT_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launchEnvironment["YEBISU_QA_START_SELECTION"] = "double-tap"
        app.launch()
        let ready = try qa.waitState("\(host) terminal connected and painted", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && !$0.isNull("surface")
        }
        events.append(["stage": "ready", "state": ready.raw])
        try qa.press(QAIds.terminalInput)
        let open = try qa.press(QAIds.paletteStatus, what: "painted \(host) palette") {
            self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "status-open", "state": open.raw])
        let initialSession = palette(open)["session"] as? Int
        XCUIDevice.shared.orientation = .landscapeLeft
        let landscape = try qa.waitState("palette stays painted after rotation", timeout: 30) {
            guard let viewport = $0.raw["viewport"] as? [Double], viewport.count == 2 else { return false }
            return viewport[0] > viewport[1] && self.paintedPalette($0, host: host, style: style)
                && self.palette($0)["session"] as? Int == initialSession
        }
        events.append(["stage": "rotation", "state": landscape.raw])
        XCUIDevice.shared.orientation = .portrait
        try qa.waitState("palette stays painted after rotating back", timeout: 30) {
            guard let viewport = $0.raw["viewport"] as? [Double], viewport.count == 2 else { return false }
            return viewport[1] > viewport[0] && self.paintedPalette($0, host: host, style: style)
                && self.palette($0)["session"] as? Int == initialSession
        }
        let peerBefore = open.peerInputs
        app.typeText("palette-query-only")
        let typed = try qa.waitState("palette field received query", timeout: 20) {
            self.palette($0)["query"] as? String == "palette-query-only"
                && self.paintedPalette($0, host: host, style: style, requireSelection: false)
        }
        XCTAssertEqual(typed.peerInputs, peerBefore, "palette query reached terminal peer")
        app.typeKey(XCUIKeyboardKey.downArrow.rawValue, modifierFlags: [])
        typeReturn(app)
        app.typeKey("a", modifierFlags: .command)
        app.typeKey("c", modifierFlags: .command)
        app.typeKey("x", modifierFlags: .command)
        try qa.waitState("cut clears only palette field", timeout: 20) {
            self.palette($0)["query"] as? String == "" && self.palette($0)["open"] as? Bool == true
        }
        app.typeKey("v", modifierFlags: .command)
        let pasted = try qa.waitState("paste restores palette query", timeout: 20) {
            self.palette($0)["query"] as? String == "palette-query-only"
                && self.paintedPalette($0, host: host, style: style, requireSelection: false)
        }
        XCTAssertEqual(pasted.peerInputs, peerBefore, "palette navigation or clipboard reached terminal peer")
        events.append(["stage": "query", "state": pasted.raw])
        let closed = try qa.press(QAIds.paletteClose, what: "palette closed") {
            self.palette($0)["open"] as? Bool == false
        }
        events.append(["stage": "closed", "state": closed.raw])
        try qa.waitState("terminal retirement settled after close", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("Q")
        let oneFrame = try qa.waitState("one terminal input frame arrived", timeout: 20) { $0.peerInputs == peerBefore + 1 }
        events.append(["stage": "one-frame", "state": oneFrame.raw])
        app.typeText("palette-status-sentinel")
        let delivered = try qa.waitState("fresh terminal input received", timeout: 20) { $0.peerInputs > oneFrame.peerInputs }
        events.append(["stage": "status-sentinel", "state": delivered.raw])
        try qa.press(QAIds.tabsMore, what: "overflow menu open") { $0.string("menu") == "overflow" }
        let overflow = try qa.press("qa.menu.command-palette", what: "overflow painted palette") {
            self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "overflow-open", "state": overflow.raw])
        app.typeText("Toggle Sidebar")
        let searched = try qa.waitState("sidebar command is selected", timeout: 20) {
            self.palette($0)["selected_id"] as? String == "toggle_sidebar" && self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "overflow-query", "state": searched.raw])
        let ran = try qa.press(QAIds.paletteRowToggleSidebar, what: "one sidebar command closed palette") {
            let value = self.palette($0)
            return value["open"] as? Bool == false && value["last_activation"] as? String == "toggle_sidebar"
                && value["activation_count"] as? Int == 1
        }
        events.append(["stage": "overflow-run", "state": ran.raw])
        try qa.waitState("terminal retirement settled after command", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-command-sentinel")
        let commandDelivered = try qa.waitState("terminal receives input after palette command", timeout: 20) {
            $0.peerInputs > delivered.peerInputs
        }
        events.append(["stage": "overflow-sentinel", "state": commandDelivered.raw])
        try choosePaletteMenu(app)
        let menuOpen = try qa.waitState("native menu painted palette", timeout: 20) { self.paintedPalette($0, host: host, style: style) }
        events.append(["stage": "menu-open", "state": menuOpen.raw])
        try choosePaletteMenu(app)
        let menuClosed = try qa.waitState("second native selection closes palette", timeout: 20) {
            self.palette($0)["open"] as? Bool == false
        }
        events.append(["stage": "menu-closed", "state": menuClosed.raw])
        try qa.waitState("terminal retirement settled after native menu", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-menu-sentinel")
        let menuDelivered = try qa.waitState("terminal receives input after native menu", timeout: 20) {
            $0.peerInputs > commandDelivered.peerInputs
        }
        events.append(["stage": "menu-sentinel", "state": menuDelivered.raw])
        // A Return without effect says something only once one had an effect, in the same field.
        app.typeKey("p", modifierFlags: [.command, .shift])
        try qa.waitState("palette painted for Return", timeout: 20) { self.paintedPalette($0, host: host, style: style) }
        app.typeText("Toggle Sidebar")
        try qa.waitState("sidebar command is selected for Return", timeout: 20) {
            self.palette($0)["selected_id"] as? String == "toggle_sidebar" && self.paintedPalette($0, host: host, style: style)
        }
        typeReturn(app)
        let returned = try qa.waitState("Return runs an available row", timeout: 20) {
            let value = self.palette($0)
            return value["open"] as? Bool == false && value["last_activation"] as? String == "toggle_sidebar"
                && value["activation_count"] as? Int == 2
        }
        events.append(["stage": "return-run", "state": returned.raw])
        try qa.waitState("terminal retirement settled after Return", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-return-sentinel")
        let returnDelivered = try qa.waitState("terminal receives input after Return", timeout: 20) {
            $0.peerInputs > menuDelivered.peerInputs
        }
        events.append(["stage": "return-sentinel", "state": returnDelivered.raw])
        app.typeKey("p", modifierFlags: [.command, .shift])
        let chord = try qa.waitState("keyboard chord painted palette", timeout: 20) {
            self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "chord-open", "state": chord.raw])
        app.typeText("Tab 9")
        try qa.waitState("unavailable tab row painted", timeout: 20) {
            let value = self.palette($0)
            guard let rows = value["rows"] as? [[String: Any]],
                  let row = rows.first(where: { $0["id"] as? String == "focus_tab_9" }) else { return false }
            return row["available"] as? Bool == false && row["reason"] is String
                && value["selected_id"] as? String == "focus_tab_9"
                && self.paintedPalette($0, host: host, style: style)
        }
        // The app counts each choice it refuses, so the tap and the Return are both seen to arrive.
        let before = palette(returned)["refused_count"] as? Int ?? 0
        let refused = { (state: QAState, count: Int) in
            self.palette(state)["open"] as? Bool == true && self.palette(state)["activation_count"] as? Int == 2
                && self.palette(state)["refused_count"] as? Int == before + count
        }
        try qa.press(QAIds.paletteRowTab9, what: "unavailable row stays in palette") { refused($0, 1) }
        typeReturn(app)
        let disabled = try qa.waitState("unavailable Return is refused", timeout: 20) { refused($0, 2) }
        XCTAssertEqual(disabled.peerInputs, returnDelivered.peerInputs, "unavailable command leaked to peer")
        events.append(["stage": "disabled-refused", "state": disabled.raw])
        let outside = try qa.press(QAIds.paletteBackdrop, at: CGVector(dx: 0.02, dy: 0.5), what: "outside press closes palette") {
            self.palette($0)["open"] as? Bool == false
        }
        events.append(["stage": "outside-closed", "state": outside.raw])
        try qa.waitState("terminal retirement settled after outside press", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-outside-sentinel")
        let outsideDelivered = try qa.waitState("terminal receives input after outside press", timeout: 20) {
            $0.peerInputs > returnDelivered.peerInputs
        }
        events.append(["stage": "outside-sentinel", "state": outsideDelivered.raw])
        app.typeKey("p", modifierFlags: [.command, .shift])
        let settingsPalette = try qa.waitState("settings palette painted", timeout: 20) {
            self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "settings-palette", "state": settingsPalette.raw])
        let settings = try qa.press(QAIds.paletteSettings, what: "Input Settings opened") {
            $0.string("sheet") == "settings" && $0.string("settings_page") == "input"
                && self.palette($0)["open"] as? Bool == false
        }
        events.append(["stage": "settings-open", "state": settings.raw])
        try qa.press(QAIds.settingsClose, what: "Input Settings closed") { $0.isNull("sheet") }
        try qa.waitState("terminal retirement settled after Settings", timeout: 20) {
            self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-settings-sentinel")
        let settingsDelivered = try qa.waitState("terminal receives input after Settings", timeout: 20) {
            $0.peerInputs > outsideDelivered.peerInputs
        }
        events.append(["stage": "settings-sentinel", "state": settingsDelivered.raw])
        app.typeKey("p", modifierFlags: [.command, .shift])
        let lifecycle = try qa.waitState("palette painted before background", timeout: 20) {
            self.paintedPalette($0, host: host, style: style)
        }
        events.append(["stage": "lifecycle-open", "state": lifecycle.raw])
        let other = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        other.activate()
        XCTAssertTrue(other.wait(for: .runningForeground, timeout: 30), "other app did not reach foreground")
        try requireState(app, [.runningBackground, .runningBackgroundSuspended], "palette app left foreground")
        app.activate()
        try requireState(app, [.runningForeground], "palette app returned to foreground")
        let foreground = try qa.waitState("backgrounded palette retired", timeout: 30) {
            $0.active && self.palette($0)["open"] as? Bool == false
                && ($0.raw["lifecycle_inactive"] as? Int ?? 0) > (lifecycle.raw["lifecycle_inactive"] as? Int ?? 0)
        }
        events.append(["stage": "foreground", "state": foreground.raw])
        try qa.waitState("terminal reconnected and retirement settled after background", timeout: 60) {
            $0.bool("connected") == true && !$0.isNull("input_pane")
                && self.palette($0)["retirement_pending"] as? Bool == false
        }
        app.typeText("palette-lifecycle-sentinel")
        let lifecycleDelivered = try qa.waitState("terminal receives input after background", timeout: 20) {
            $0.peerInputs > settingsDelivered.peerInputs
        }
        events.append(["stage": "lifecycle-sentinel", "state": lifecycleDelivered.raw])
        app.typeText("palette-fifo-fence")
        let fenced = try qa.waitState("terminal FIFO fence received", timeout: 20) {
            $0.peerInputs > lifecycleDelivered.peerInputs
        }
        events.append(["stage": "fifo-fence", "state": fenced.raw])
        save("palette-\(host)-\(style)")
        XCTAssertEqual(app.state, .runningForeground)
    }

    func testPaletteHerdr1() throws { try paletteScenario(core: false, prefix: false) }
    func testPaletteHerdr1Prefix() throws { try paletteScenario(core: false, prefix: true) }
    func testPaletteHerdr2() throws { try paletteScenario(core: true, prefix: false) }
    func testPaletteHerdr2Prefix() throws { try paletteScenario(core: true, prefix: true) }

    /// Focused diagnostic for the background/reconnect owner transition.
    func testPaletteBackgroundHerdr2() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var events: [[String: Any]] = []
        defer {
            if let data = try? JSONSerialization.data(withJSONObject: events, options: [.sortedKeys]) {
                let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
                attachment.name = "palette-herdr2-background-events.json"
                attachment.lifetime = .keepAlways
                add(attachment)
            }
        }
        app.terminate()
        app.launchEnvironment["YEBISU_PALETTE_QA"] = "herdr2"
        app.launchEnvironment["YEBISU_CORE_QA"] = "1"
        app.launchEnvironment["YEBISU_SMOKE_OBSERVE"] = "1"
        app.launchEnvironment["YEBISU_INPUT_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launch()
        try qa.waitState("core terminal connected", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && !$0.isNull("surface")
        }
        try qa.press(QAIds.terminalInput)
        let open = try qa.press(QAIds.paletteStatus, what: "painted core palette") {
            self.paintedPalette($0, host: "herdr2", style: "ipad")
        }
        events.append(["stage": "open", "state": open.raw])
        let other = XCUIApplication(bundleIdentifier: "com.apple.mobilesafari")
        other.activate()
        XCTAssertTrue(other.wait(for: .runningForeground, timeout: 30))
        try requireState(app, [.runningBackground, .runningBackgroundSuspended], "core left foreground")
        app.activate()
        try requireState(app, [.runningForeground], "core returned to foreground")
        let ready = try qa.waitState("core retired palette and reconnected", timeout: 60) {
            $0.active && $0.bool("connected") == true && !$0.isNull("input_pane")
                && self.palette($0)["open"] as? Bool == false
                && self.palette($0)["retirement_pending"] as? Bool == false
                && ($0.raw["lifecycle_inactive"] as? Int ?? 0) > (open.raw["lifecycle_inactive"] as? Int ?? 0)
        }
        events.append(["stage": "ready", "state": ready.raw])
        app.typeText("background-sentinel")
        let sent = try qa.waitState("core received fresh input", timeout: 20) { $0.peerInputs > ready.peerInputs }
        events.append(["stage": "sent", "state": sent.raw])
        app.typeText("background-fifo-fence")
        let fence = try qa.waitState("core received FIFO fence", timeout: 20) { $0.peerInputs > sent.peerInputs }
        events.append(["stage": "fence", "state": fence.raw])
    }
}
