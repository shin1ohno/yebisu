import XCTest

// #229: the terminal keys on the software keyboard's own shortcuts bar. Docked, the keys are
// the bar's items (`key-bar-<name>`, UIKit's own buttons with herdr-uikit's identifiers) and
// the in-app band shows only the pane pager. Floating, UIKit draws no bar items, so the in-app
// band shows the same keys at the window's bottom (its ctrl key is marked qa.keyband.ctrl).
// Every step is confirmed by qa.state: `key_bar` (surface, placement, latch, item count) and
// `peer.keys` (the mock peer's last key presses, `Char('c')/2` for Control-C). XCUITest cannot
// split the keyboard (herdr-uikit docs/keyboard-bar.md), so testKeyboardBarSplit (#276) asks the
// Simulator build to (YEBISU_QA_SPLIT_KEYBOARD, key_band/qa_split.rs, private API compiled for the
// Simulator only); a device's split stays an owner device check. keyboard-bar-check.py runs these
// tests and keeps the screenshots. Simulator results do not prove real IME or hardware keyboard
// behaviour (AGENTS.md).
extension SmokeQA {
    private static let keyboardBarEnvironment = [
        "YEBISU_TERMINAL_QA": "1",
        "YEBISU_SMOKE_OBSERVE": "1",
        "YEBISU_QA_AX": "1",
        "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY": "1",
    ]

    private func keyBar(_ state: QAState) -> [String: Any] {
        state.raw["key_bar"] as? [String: Any] ?? [:]
    }

    private func surface(_ state: QAState) -> String { keyBar(state)["surface"] as? String ?? "" }
    private func placement(_ state: QAState) -> String { keyBar(state)["placement"] as? String ?? "" }
    private func latch(_ state: QAState) -> [String] { keyBar(state)["latch"] as? [String] ?? [] }
    private func items(_ state: QAState) -> Int { keyBar(state)["items"] as? Int ?? -1 }

    private func peerKeys(_ state: QAState) -> [String] {
        (state.raw["peer"] as? [String: Any])?["keys"] as? [String] ?? []
    }

    private func report(_ qa: QAAx, _ step: String) {
        guard let state = qa.read() else {
            print("KBAR \(step) qa.state unreadable")
            return
        }
        let bar = (try? JSONSerialization.data(withJSONObject: keyBar(state), options: [.sortedKeys]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        print("KBAR \(step) keyboard=\(state.keyboard) key_bar=\(bar) peer.keys=\(peerKeys(state).suffix(3))")
        save("kbar-\(step)")
    }

    /// UIKit's bar button (or menu entry) with herdr-uikit's identifier, or its label.
    private func barButton(_ app: XCUIApplication, _ id: String, label: String) -> XCUIElement {
        let byId = app.descendants(matching: .any).matching(identifier: id).firstMatch
        if byId.exists { return byId }
        return app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    private func tapBar(_ app: XCUIApplication, _ id: String, label: String, _ step: String) {
        let button = barButton(app, id, label: label)
        let found = button.waitForExistence(timeout: 5)
        print("KBAR \(step) \(id) exists=\(found) frame=\(found ? NSCoder.string(for: button.frame) : "-") hittable=\(found && button.isHittable)")
        XCTAssertTrue(found && button.isHittable, "\(step): \(id) is on the keyboard bar")
        if found { button.tap() }
    }

    private func softwareLetter(_ app: XCUIApplication, _ letter: String) {
        let keys = app.keyboards.keys
        let key = keys[letter].exists ? keys[letter] : keys[letter.uppercased()]
        print("KBAR software key \(letter): exists=\(key.exists)")
        key.tap()
    }

    /// The keyboard is docked again after a pinch-out (it stays floating across launches).
    private func dockKeyboard(_ app: XCUIApplication, _ qa: QAAx, _ step: String) {
        for attempt in 0..<4 {
            if let state = qa.read(), placement(state) == "docked" { return }
            print("KBAR \(step) dock attempt \(attempt)")
            app.keyboards.firstMatch.pinch(withScale: 4.0, velocity: 3.0)
            _ = try? qa.waitState("\(step): docked", timeout: 4) { self.placement($0) == "docked" }
        }
    }

    private func launchKeyboard(_ app: XCUIApplication, _ qa: QAAx, _ environment: [String: String],
                                _ step: String) throws {
        app.terminate()
        app.launchEnvironment = environment
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        try waitTerminal(qa, "\(step): the wire-peer terminal is connected")
        try qa.press(QAIds.terminalInput, effect: 10, what: "\(step): the software keyboard is up") {
            $0.keyboardUp || self.placement($0) == "floating"
        }
    }

    func testKeyboardBarStates() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "docked")
        dockKeyboard(app, qa, "docked")

        // Docked: the keys are on the keyboard's bar; the in-app band is gone.
        let docked = try qa.waitState("docked: keys on the keyboard bar", timeout: 10) {
            self.surface($0) == "bar" && self.placement($0) == "docked" && self.items($0) > 0
        }
        print("KBAR docked items=\(items(docked))")
        report(qa, "docked")
        tapBar(app, "key-bar-ctrl", label: "Control", "docked")
        try qa.waitState("docked: the bar's ctrl latched", timeout: 5) { self.latch($0) == ["ctrl"] }
        report(qa, "docked-latched")
        let before = peerKeys(try qa.waitState("docked: peer keys", timeout: 5) { _ in true }).count
        softwareLetter(app, "c")
        let sent = try qa.waitState("docked: ctrl then c sends Control-C", timeout: 10) {
            self.peerKeys($0).last == "Char('c')/2" && self.latch($0).isEmpty
        }
        print("KBAR docked sent \(peerKeys(sent).suffix(max(1, peerKeys(sent).count - before)))")
        report(qa, "docked-sent")

        // The … menu: Paste, the Herdr prefix, | ~ / - and Hide keyboard.
        let inputs = (try qa.waitState("menu: peer inputs", timeout: 5) { _ in true }).peerInputs
        tapBar(app, "key-bar-more", label: "More keys", "menu")
        let pipe = barButton(app, "key-bar-pipe", label: "Vertical bar")
        let opened = pipe.waitForExistence(timeout: 5)
        print("KBAR menu pipe exists=\(opened)")
        save("kbar-menu")
        XCTAssertTrue(opened, "menu: the … menu lists Vertical bar")
        if opened { pipe.tap() }
        try qa.waitState("menu: Vertical bar reaches the peer", timeout: 10) { $0.peerInputs > inputs }
        report(qa, "menu-sent")

        // Floating: UIKit draws no bar items; the in-app band has the same keys.
        app.keyboards.firstMatch.pinch(withScale: 0.4, velocity: -1.5)
        sleep(2)
        let pinched = app.keyboards.firstMatch
        print("KBAR pinched keyboards=\(app.keyboards.count) frame=\(pinched.exists ? NSCoder.string(for: pinched.frame) : "none")")
        report(qa, "pinched")
        try qa.waitState("floating: keys on the in-app band", timeout: 10) {
            self.surface($0) == "band" && self.placement($0) == "floating"
        }
        report(qa, "floating")
        let onBar = barButton(app, "key-bar-ctrl", label: "Control")
        print("KBAR floating key-bar-ctrl exists=\(onBar.exists) hittable=\(onBar.exists && onBar.isHittable)")
        try qa.press(QAIds.keyBandCtrl, effect: 5, what: "floating: the band's ctrl latched") {
            self.latch($0) == ["ctrl"]
        }
        report(qa, "floating-latched")
        softwareLetter(app, "c")
        try qa.waitState("floating: ctrl then c sends Control-C", timeout: 10) {
            self.peerKeys($0).last == "Char('c')/2" && self.latch($0).isEmpty
        }
        report(qa, "floating-sent")

        // Leave the Simulator's keyboard docked for the next test.
        try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "redock")
        dockKeyboard(app, qa, "redock")
        report(qa, "redocked")
        XCTAssertEqual(app.state, .runningForeground)
    }

    private func split(_ state: QAState) -> Bool? { keyBar(state)["split"] as? Bool }

    /// #276: on a split keyboard UIKit squeezes the bar's items over the left half until they
    /// overlap, so the keys move to the in-app band and the bar has none. The Simulator build
    /// splits the keyboard 1.5 s after it docks (without animation, so the frame and the bottom
    /// inset stay docked); a launch asking for `merge` joins it again.
    func testKeyboardBarSplit() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var environment = Self.keyboardBarEnvironment
        environment["YEBISU_QA_SPLIT_KEYBOARD"] = "split"
        // A failed step must not leave the Simulator's keyboard split for the next test.
        var joined = false
        addTeardownBlock {
            if joined { return }
            var merge = Self.keyboardBarEnvironment
            merge["YEBISU_QA_SPLIT_KEYBOARD"] = "merge"
            try? self.launchKeyboard(app, qa, merge, "teardown merge")
            // The merge runs 1.5 s after the keyboard spans the screen; the split outlives a
            // relaunch, so the next test would start on a split keyboard.
            sleep(3)
            _ = try? qa.waitState("teardown: merged", timeout: 10) { self.split($0) == false }
        }
        try launchKeyboard(app, qa, environment, "split")
        dockKeyboard(app, qa, "split")

        // Split: the band has the keys and the bar none (qa.state `key_bar.split` says why).
        let onBand = try qa.waitState("split: keys on the in-app band", timeout: 15) {
            self.surface($0) == "band" && self.items($0) == 0
        }
        print("KBAR split split=\(self.split(onBand).map(String.init) ?? "-") items=\(items(onBand)) placement=\(placement(onBand))")
        XCTAssertEqual(self.split(onBand), true, "split: herdr-uikit reports the split bar")
        report(qa, "split")
        let onBar = app.descendants(matching: .any).matching(identifier: "key-bar-ctrl").firstMatch
        print("KBAR split key-bar-ctrl exists=\(onBar.exists)")
        XCTAssertFalse(onBar.exists, "split: no ctrl on the keyboard's bar")
        try qa.press(QAIds.keyBandCtrl, effect: 5, what: "split: the band's ctrl latched") {
            self.latch($0) == ["ctrl"]
        }
        report(qa, "split-latched")
        softwareLetter(app, "c")
        try qa.waitState("split: ctrl then c sends Control-C", timeout: 10) {
            self.peerKeys($0).last == "Char('c')/2" && self.latch($0).isEmpty
        }
        report(qa, "split-sent")

        // Merged again: the bar's keys come back and the band shows only the pager.
        environment["YEBISU_QA_SPLIT_KEYBOARD"] = "merge"
        try launchKeyboard(app, qa, environment, "merge")
        // The split outlives the relaunch (run 11); the merge comes 1.5 s after the keyboard
        // spans the screen, and the bar keys come back after it.
        sleep(3)
        let merged = try qa.waitState("merge: keys on the keyboard bar", timeout: 15) {
            self.split($0) == false && self.surface($0) == "bar" && self.placement($0) == "docked"
                && self.items($0) > 0
        }
        joined = true
        print("KBAR merged items=\(items(merged))")
        report(qa, "merged")
        tapBar(app, "key-bar-ctrl", label: "Control", "merged")
        try qa.waitState("merged: the bar's ctrl latched", timeout: 5) { self.latch($0) == ["ctrl"] }
        report(qa, "merged-latched")
        XCTAssertEqual(app.state, .runningForeground)
    }

    /// Negative control: a hardware keyboard alone (CoreSimulator reports one unless the launch
    /// opts out with YEBISU_QA_KEY_BAND_SOFTWARE_ONLY) shows no keys on the bar or the band.
    func testKeyboardBarHardwareOnly() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var environment = Self.keyboardBarEnvironment
        environment.removeValue(forKey: "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY")
        app.terminate()
        app.launchEnvironment = environment
        XCUIDevice.shared.orientation = .portrait
        app.launch()
        try waitTerminal(qa, "hardware: the wire-peer terminal is connected")
        _ = try? qa.press(QAIds.terminalInput, effect: 5, what: "hardware: the terminal takes input") { _ in true }
        let state = try qa.waitState("hardware: no keys anywhere", timeout: 10) {
            self.surface($0) == "none" && self.items($0) == 0
        }
        print("KBAR hardware items=\(items(state)) surface=\(surface(state))")
        report(qa, "hardware")
        let onBar = barButton(app, "key-bar-ctrl", label: "Control")
        print("KBAR hardware key-bar-ctrl exists=\(onBar.exists)")
        XCTAssertFalse(onBar.exists && onBar.isHittable, "hardware: no ctrl on the keyboard bar")
    }
}
