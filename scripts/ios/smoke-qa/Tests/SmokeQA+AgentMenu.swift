import XCTest

// SH1-347: a sidebar AGENTS row's menu opens on a long press and on a pointer's secondary click,
// on Herdr 1 and Herdr 2 rows. Herdr 1 lists Open, Pin Agent / Unpin Agent, Rename… and Send Esc; Herdr 2
// the same without Rename…, and its Open focuses that agent. Every step is read from qa.state: `agent_menu` (the
// open menu's kind, host, pane and items), `pane` (the focused pane), `rename` and the counters
// `agent_menu_secondary` and `agent_menu_open`. Controls are pressed by QA identifier.
// scripts/ios/agent-menu-check.py also reads the receiving side after the app stops: the Herdr 1
// wire peer's pane.focus requests and the mock core's agent-menu-core.jsonl. A Simulator's
// rightClick is not a real trackpad's two-finger tap (AGENTS.md).
extension SmokeQA {
    private func agentMenu(_ state: QAState) -> [String: Any]? {
        state.raw["agent_menu"] as? [String: Any]
    }

    /// Prints one line agent-menu-check.py reads: a step and the counters at that point.
    private func agentMenuReceipt(_ step: String, _ state: QAState) {
        let record: [String: Any] = [
            "step": step,
            "secondary": state.count("agent_menu_secondary"),
            "open": state.count("agent_menu_open"),
            "pane": state.string("pane") ?? NSNull(),
        ]
        if let data = try? JSONSerialization.data(withJSONObject: record, options: [.sortedKeys]),
           let line = String(data: data, encoding: .utf8) {
            print("AGENT MENU receipt \(line)")
        }
    }

    /// Opens the menu of the row `id` with a long press or a secondary click and checks it is
    /// that row's, of `kind`, listing `items`. The first pointer event after a launch can be lost
    /// before GPUI sees it (SmokeQA+SpaceMenu.swift), so a click the app never counted
    /// (`agent_menu_secondary` unchanged) is sent once more.
    private func openAgentMenu(_ app: XCUIApplication, _ qa: QAAx, row id: String, kind: String,
                               items: [String], secondary: Bool) throws {
        let before = try qa.waitState("qa.state before the agent menu") { $0.active && $0.windowFrame(id) != nil }
        let frame = try XCTUnwrap(before.windowFrame(id))
        let point = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: frame.midX, dy: frame.midY))
        let opened = { (state: QAState) -> Bool in
            guard let menu = self.agentMenu(state) else { return false }
            return menu["kind"] as? String == kind && menu["items"] as? [String] == items
                && (!secondary || state.count("agent_menu_secondary") == before.count("agent_menu_secondary") + 1)
        }
        guard secondary else {
            point.press(forDuration: 1.2)
            try qa.waitState("the \(kind) agent menu is open", timeout: 10, opened)
            return
        }
        point.rightClick()
        if (try? qa.waitState("the \(kind) agent menu is open", timeout: 5, opened)) != nil {
            return
        }
        let seen = try qa.waitState("qa.state after the click") { _ in true }
        guard seen.count("agent_menu_secondary") == before.count("agent_menu_secondary") else {
            XCTFail("AGENT MENU the click reached the app but opened no \(kind) menu: \(seen.text)")
            return
        }
        print("AGENT MENU the secondary click on \(id) was not seen; clicking once more")
        QAAx.resend(kind: "agent-menu-click", id: id, reason: "agent_menu_secondary did not move")
        point.rightClick()
        try qa.waitState("the \(kind) agent menu is open", timeout: 10, opened)
    }

    /// Closes the open menu by a press on the AGENTS heading (an inert place outside it).
    private func dismissAgentMenu(_ qa: QAAx) throws {
        try qa.press(QAIds.sidebarAgentsHeading, what: "the agent menu is closed") { self.agentMenu($0) == nil }
    }

    private func launchAgentMenu(_ environment: [String: String], _ ready: String,
                                 _ predicate: @escaping (QAState) -> Bool) throws -> (XCUIApplication, QAAx) {
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        app.terminate()
        app.launchEnvironment = environment
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launchEnvironment["YEBISU_QA_AX_FRAMES"] = "1"
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        let qa = QAAx(app, useWindowFrames: true)
        try qa.waitState(ready, timeout: 60, predicate)
        try qa.hideKeyboard("agent menu launch")
        return (app, qa)
    }

    /// S1: the Herdr 1 wire peer's focused agent row.
    func testAgentMenuHerdr1() throws {
        continueAfterFailure = false
        executionTimeAllowance = 900
        let (app, qa) = try launchAgentMenu(Self.renameEnvironment, "the wire-peer terminal is connected") {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && $0.isNull("sheet")
                && $0.active && $0.windowFrame(QAIds.sidebarCurrentAgent) != nil
        }
        let row = QAIds.sidebarCurrentAgent
        let start = try qa.waitState("the focused pane") { $0.string("pane") != nil }
        let pane = try XCTUnwrap(start.string("pane"))
        agentMenuReceipt("h1-start", start)
        // S1-a: a long press opens Open, Pin Agent, Rename…, Mute Alerts, Send Esc; nothing moves.
        try openAgentMenu(app, qa, row: row, kind: "herdr1", items: ["open", "pin", "rename", "mute", "send-esc"], secondary: false)
        save("agent-menu-h1-long-press")
        let shown = try qa.waitState("the menu's row") { _ in true }
        XCTAssertEqual(agentMenu(shown)?["pane"] as? String, pane, shown.text)
        XCTAssertEqual(shown.string("pane"), pane, "opening the menu moves nothing")
        try dismissAgentMenu(qa)
        // S1-b: a secondary click opens the same menu.
        try openAgentMenu(app, qa, row: row, kind: "herdr1", items: ["open", "pin", "rename", "mute", "send-esc"], secondary: true)
        save("agent-menu-h1-secondary")
        // S1-c: Pin Agent pins; the menu then says Unpin Agent, which unpins.
        try qa.press(QAIds.sidebarAgentPin, what: "the menu closes after Pin") { self.agentMenu($0) == nil }
        try openAgentMenu(app, qa, row: row, kind: "herdr1", items: ["open", "unpin", "rename", "mute", "send-esc"], secondary: true)
        try qa.press(QAIds.sidebarAgentPin, what: "the menu closes after Unpin") { self.agentMenu($0) == nil }
        try openAgentMenu(app, qa, row: row, kind: "herdr1", items: ["open", "pin", "rename", "mute", "send-esc"], secondary: false)
        // S1-d: Rename… opens the agent row's rename field.
        try qa.press(QAIds.sidebarAgentRename, what: "the rename starts over the agent row") {
            self.renameState($0)["open"] as? Bool == true && self.renameState($0)["anchor"] as? String == "AgentRow"
        }
        save("agent-menu-h1-rename")
        app.typeText("\u{1b}")
        _ = try? qa.waitState("the rename ends", timeout: 15) { self.renameState($0)["open"] as? Bool == false }
        outside(app)
        // S1-e: Open focuses the row's pane once (agent-menu-check.py counts the pane.focus).
        try openAgentMenu(app, qa, row: row, kind: "herdr1", items: ["open", "pin", "rename", "mute", "send-esc"], secondary: true)
        let open = try qa.press(QAIds.sidebarAgentOpen, what: "Open closes the menu") {
            self.agentMenu($0) == nil && $0.count("agent_menu_open") == 1
        }
        let end = try qa.waitState("Open's pane", timeout: 10) { $0.string("pane") == pane }
        agentMenuReceipt("h1-end", end)
        XCTAssertEqual(open.count("agent_menu_secondary"), end.count("agent_menu_secondary"))
        // agent-menu-check.py requires this attachment, so a filtered-out test cannot pass unseen.
        save("agent-menu-h1")
        XCTAssertEqual(app.state, .runningForeground)
        app.terminate()
    }

    /// S2: the Herdr 2 mock (two-spaces document), whose t2 reports an agent status.
    func testAgentMenuHerdr2() throws {
        continueAfterFailure = false
        executionTimeAllowance = 900
        let (app, qa) = try launchAgentMenu(
            ["YEBISU_CORE_QA": "1", "YEBISU_CORE_DOC_QA": "two-spaces", "YEBISU_AGENT_MENU_QA": "1"],
            "t1 is focused and t2's agent row is drawn") {
            $0.herdrDocState == "readable" && $0.bool("connected") == true && $0.coreTerminal(0) == "t1"
                && $0.string("pane") == "t1" && $0.windowFrame(QAIds.sidebarCoreAgent) != nil
        }
        let row = QAIds.sidebarCoreAgent
        let start = try qa.waitState("the baseline") { _ in true }
        agentMenuReceipt("h2-start", start)
        // S2-a: a long press opens Open, Pin Agent, Mute Alerts, Send Esc; nothing moves.
        try openAgentMenu(app, qa, row: row, kind: "herdr2", items: ["open", "pin", "mute", "send-esc"], secondary: false)
        save("agent-menu-h2-long-press")
        let shown = try qa.waitState("the menu's row") { _ in true }
        XCTAssertEqual(agentMenu(shown)?["pane"] as? String, "t2", shown.text)
        XCTAssertEqual(shown.string("pane"), "t1", "opening the menu moves nothing")
        try dismissAgentMenu(qa)
        // S2-b: a secondary click opens it too; Open focuses t2.
        try openAgentMenu(app, qa, row: row, kind: "herdr2", items: ["open", "pin", "mute", "send-esc"], secondary: true)
        save("agent-menu-h2-secondary")
        agentMenuReceipt("h2-before-open", try qa.waitState("before Open") { _ in true })
        try qa.press(QAIds.sidebarAgentOpen, what: "Open closes the menu") {
            self.agentMenu($0) == nil && $0.count("agent_menu_open") == 1
        }
        let end = try qa.waitState("t2 is focused", timeout: 20) { $0.string("pane") == "t2" }
        agentMenuReceipt("h2-end", end)
        save("agent-menu-h2")
        XCTAssertEqual(app.state, .runningForeground)
        app.terminate()
    }
}
