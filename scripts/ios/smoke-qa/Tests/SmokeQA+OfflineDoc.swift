import XCTest

extension SmokeQA {
    private func offlineDoc(_ state: QAState) -> [String: Any] {
        state.raw["offline_doc"] as? [String: Any] ?? [:]
    }

    private func offlineSpaces(_ state: QAState) -> [[String: Any]] {
        let rows = offlineDoc(state)["rows"] as? [String: Any] ?? [:]
        return (rows["spaces"] as? [[String: Any]] ?? []).filter { $0["host"] as? String == "qa-alpha" }
    }

    private func offlineAttachment(_ state: QAState, name: String) throws {
        let data = try JSONSerialization.data(withJSONObject: state.raw, options: [.sortedKeys])
        let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func runOfflineDoc(_ beta: String) throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        app.terminate()
        app.launchEnvironment["YEBISU_CORE_QA"] = "1"
        app.launchEnvironment["YEBISU_CORE_OFFLINE_DOC_QA"] = "1"
        app.launchEnvironment["YEBISU_CORE_OFFLINE_DOC_BETA"] = beta
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launchEnvironment["YEBISU_TERMINAL_QA"] = "1"
        app.launchEnvironment["YEBISU_BOARD_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_START_SELECTION"] = "double-tap"
        app.launch()
        let qa = QAAx(app)
        let ready = try qa.waitState("alpha document rows", timeout: 60) {
            self.offlineDoc($0)["selected_host"] as? String == "qa-alpha"
                && $0.bool("connected") == true && self.offlineSpaces($0).count == 2
        }
        XCTAssertEqual(offlineSpaces(ready).compactMap { $0["name"] as? String }, ["Build", "beta"])
        try qa.hideKeyboard("offline doc initial")
        try qa.press(QAIds.offlineDocSecond, timeout: 30, what: "alpha second space selected") {
            self.offlineDoc($0)["surface_terminal"] as? String == "t30"
        }
        let before = try qa.waitState("alpha second surface", timeout: 30) {
            self.offlineDoc($0)["surface_terminal"] as? String == "t30"
        }
        try offlineAttachment(before, name: "offline-doc-\(beta)-before")
        save("offline-doc-screen-\(beta)-before")
        try qa.press(QAIds.sidebarHostBeta, timeout: 30, what: "beta selected and alpha retained") {
            self.offlineDoc($0)["selected_host"] as? String == "qa-beta"
                && $0.bool("connected") == true
                && self.offlineSpaces($0).count == 2
                && self.offlineSpaces($0).allSatisfy { $0["detail"] as? String == "Not connected" }
        }
        let away = try qa.waitState("alpha offline", timeout: 30) {
            self.offlineDoc($0)["selected_host"] as? String == "qa-beta" && self.offlineSpaces($0).count == 2
        }
        try offlineAttachment(away, name: "offline-doc-\(beta)-away")
        save("offline-doc-screen-\(beta)-away")
        try qa.press(QAIds.offlineDocSecond, timeout: 30, what: "alpha second space reopened") {
            self.offlineDoc($0)["selected_host"] as? String == "qa-alpha"
                && self.offlineDoc($0)["surface_terminal"] as? String == "t30"
                && $0.bool("connected") == true
        }
        let reopened = try qa.waitState("alpha reopened", timeout: 30) {
            self.offlineDoc($0)["selected_host"] as? String == "qa-alpha" && self.offlineDoc($0)["surface_terminal"] as? String == "t30"
        }
        try offlineAttachment(reopened, name: "offline-doc-\(beta)-reopened")
        try typeIntoTerminal(app, qa, "offline-doc-marker-\(beta)\n")
        let received = try qa.waitState("marker received by alpha", timeout: 30) {
            let bytes = (self.offlineDoc($0)["receipts"] as? [[[Any]]] ?? []).first ?? []
            let text = bytes.flatMap { $0.last as? [UInt8] ?? [] }
            return String(decoding: text, as: UTF8.self).contains("offline-doc-marker-\(beta)")
        }
        try offlineAttachment(received, name: "offline-doc-\(beta)-received")
        save("offline-doc-screen-\(beta)-received")
        app.terminate()
    }

    func testOfflineDocHerdr1() throws { try runOfflineDoc("herdr1") }
    func testOfflineDocHerdr2() throws { try runOfflineDoc("herdr2") }
}
