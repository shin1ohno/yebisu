import XCTest

// #277: a split keyboard is full width and Undocked, 11 pt above the screen's bottom edge on the
// iPad mini (A20 Pro). herdr-uikit gives such a keyboard (and one just unsplit) its overlap as the
// bottom inset, so the terminal and its prompt end above it. XCUITest cannot split a keyboard;
// with YEBISU_QA_SPLIT_INSET=1 the Simulator build splits it from inside the app
// (`split_keyboard_qa.rs`: UIKit's private `setSplit:YES animated:YES`, compiled into Simulator
// builds only) two seconds after it docks, unsplits it 10 s later and docks it again 6 s after
// that. qa.state's `keyboard` is the inset the terminal takes (`fit::docked_keyboard_height`).
// split-inset-check.py runs this test. Simulator results do not prove a device's split
// keyboard frame (AGENTS.md); that is an owner device check.
extension SmokeQA {
    private static let splitInsetEnvironment = [
        "YEBISU_TERMINAL_QA": "1",
        "YEBISU_SMOKE_OBSERVE": "1",
        "YEBISU_QA_AX": "1",
        "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY": "1",
        "YEBISU_QA_SPLIT_INSET": "1",
    ]

    private func splitPlacement(_ state: QAState) -> String {
        (state.raw["key_bar"] as? [String: Any])?["placement"] as? String ?? ""
    }

    private func splitReport(_ qa: QAAx, _ step: String) -> QAState? {
        guard let state = qa.read() else {
            print("KBAR \(step) qa.state unreadable")
            return nil
        }
        let bar = (try? JSONSerialization.data(withJSONObject: state.raw["key_bar"] ?? [:], options: [.sortedKeys]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        print("KBAR \(step) keyboard=\(state.keyboard) key_bar=\(bar)")
        save("kbar-\(step)")
        return state
    }

    func testKeyboardSplitInset() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = Self.splitInsetEnvironment
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        try waitTerminal(qa, "split: the wire-peer terminal is connected")
        try qa.press(QAIds.terminalInput, effect: 10, what: "split: the software keyboard is up") {
            $0.keyboardUp
        }
        _ = try qa.waitState("split: docked first", timeout: 10) {
            self.splitPlacement($0) == "docked" && $0.keyboardUp
        }
        _ = splitReport(qa, "split-docked")

        // The app splits the keyboard 2 s after it docks: Undocked, with the inset kept.
        _ = try qa.waitState("split: the keyboard undocks", timeout: 20) { self.splitPlacement($0) == "undocked" }
        let split = try qa.waitState("split: the terminal ends above the split keyboard", timeout: 10) {
            self.splitPlacement($0) == "undocked" && $0.keyboard >= 300
        }
        _ = splitReport(qa, "split")
        XCTAssertGreaterThanOrEqual(split.keyboard, 300, "split: qa.state keyboard is the split keyboard's inset")

        // While split, UIKit moves the keyboard's frame below the screen for a moment about once a
        // second; herdr-uikit holds the inset through it. Evidence only: a 0.25 s dip may fall
        // between these reads.
        var samples: [String] = []
        var lowest = Double.infinity
        let until = Date().addingTimeInterval(5)
        while Date() < until {
            if let state = qa.read() {
                samples.append("\(splitPlacement(state)):\(Int(state.keyboard))")
                lowest = min(lowest, state.keyboard)
            }
            usleep(150_000)
        }
        print("KBAR split samples n=\(samples.count) lowest=\(lowest) \(samples.joined(separator: " "))")

        // 10 s after the split the app unsplits it; the keyboard stays Undocked at the bottom.
        sleep(6)
        _ = splitReport(qa, "unsplit")
        // 6 s later the app docks it again for the next test (evidence only).
        _ = try? qa.waitState("split: docked again", timeout: 15) { self.splitPlacement($0) == "docked" }
        _ = splitReport(qa, "split-redocked")
        XCTAssertEqual(app.state, .runningForeground)
    }
}
