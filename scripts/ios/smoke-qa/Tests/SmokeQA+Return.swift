import XCTest

// The window after a return from the background (herdr-app issue 2107). No check script selects
// this test yet: run it with `xcodebuild test -only-testing:SmokeOracle/SmokeQA/<name>`.
extension SmokeQA {
    /// The display link must run again after every return: typed text reaches the peer and is
    /// drawn. The terminal's own area is compared, because the status bar's clock changes alone.
    func testIssue2107TerminalDrawsAfterEachReturn() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment["YEBISU_CORE_QA"] = "1"
        app.launchEnvironment["YEBISU_SMOKE_OBSERVE"] = "1"
        app.launchEnvironment["YEBISU_INPUT_QA"] = "1"
        app.launchEnvironment["YEBISU_QA_AX"] = "1"
        app.launch()
        var before = try qa.waitState("the Herdr 2 terminal is connected and drawn", timeout: 60) {
            $0.string("screen") == "terminal" && $0.bool("connected") == true && !$0.isNull("surface")
        }
        try qa.settledKeyboard("before the first Home")
        for round in 1...3 {
            let left = qa.element(QAIds.terminalInput).screenshot().pngRepresentation
            try leaveForeground(app, qa, "round \(round): left the foreground")
            sleep(5)
            app.activate()
            try requireState(app, [.runningForeground], "round \(round): back in the foreground")
            let returned = try qa.waitState("round \(round): active and connected again", timeout: 10) {
                $0.active && $0.bool("connected") == true && !$0.isNull("input_pane")
                    && $0.count("lifecycle_active") == before.count("lifecycle_active") + 1
            }
            try typeIntoTerminal(app, qa, "after-wake-\(round)")
            before = try qa.waitState("round \(round): the peer received the text", timeout: 10) {
                $0.peerInputs > returned.peerInputs
            }
            let deadline = Date().addingTimeInterval(10)
            var drawn = false
            while !drawn && Date() < deadline {
                drawn = qa.element(QAIds.terminalInput).screenshot().pngRepresentation != left
                if !drawn { usleep(500_000) }
            }
            save("issue-2107-round-\(round)")
            XCTAssertTrue(drawn, "round \(round): the terminal still shows the frame from before Home")
        }
    }
}
