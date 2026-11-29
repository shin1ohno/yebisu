import XCTest

// #229 and #276 layout D (owner 2026-11-29): the terminal keys on the software keyboard. Normally
// they are a full-width row in the text input's inputAccessoryView: UIKit buttons with
// herdr-uikit's identifiers (`key-bar-<name>`), the flick arrow key (`key-bar-arrows`), in the row
// `herdr-keyboard-accessory`. A docked keyboard in a window under 800 pt tall (an iPad mini in
// landscape) gets the keyboard's shortcuts bar narrowed to ctrl ⌥ ⎋ ⇥ | arrows ⌘ … instead, the
// symbols in its menu. A hardware keyboard alone gets neither.
//
// Each state is confirmed by qa.state: `key_bar` (surface, layout, placement, latch, item counts,
// the bottom inset, the terminal's and the status bar's rectangles, the composition and the input
// language) and `peer.keys` (the mock peer's last key presses: `Char('c')/2` for Control-C, `Up/0`
// for an arrow). In every state the test asserts that the keys' frames do not overlap, start at
// x >= 0, end on the screen and are at least `minKeyWidth` wide; that the terminal keeps at least
// 206 pt; that the keys cover neither the status bar nor the terminal; that ctrl then c sends
// Control-C, flicks send the four arrows and a held arrow repeats. In Japanese, esc and the arrow
// key leave a composition as it was (device check K7). keyboard-bar-check.py runs this test
// (TEST_RUNNER_KBAR_* select the orientation, the states and the split) and keeps the
// screenshots. The split state needs the Simulator-only split (`YEBISU_QA_SPLIT_INSET`, #277).
// Simulator results do not prove real IME, split keyboard or hardware keyboard behaviour
// (AGENTS.md).
extension SmokeQA {
    private static let keyboardBarEnvironment = [
        "YEBISU_TERMINAL_QA": "1",
        "YEBISU_SMOKE_OBSERVE": "1",
        "YEBISU_QA_AX": "1",
        "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY": "1",
    ]

    /// The accessory row's keys, left to right, and the narrowed bar's.
    private static let rowKeys = ["ctrl", "alt", "esc", "tab", "backtick", "caret", "backslash", "bracket-left",
                                  "bracket-right", "less", "greater", "arrows", "cmd", "more", "hide"]
        .map { "key-bar-\($0)" }
    private static let barKeys = ["ctrl", "alt", "esc", "tab", "arrows", "cmd", "more"].map { "key-bar-\($0)" }
    /// A key narrower than this cannot be read or tapped (origin/main's bar went to 8.5 pt).
    private static let minKeyWidth: CGFloat = 20
    /// TERMINAL_MIN_HEIGHT (crates/yebisu/src/layout.rs).
    private static let terminalMinHeight: Double = 206

    private var kbarParameters: [String: String] { ProcessInfo.processInfo.environment }

    private func keyBar(_ state: QAState?) -> [String: Any] {
        state?.raw["key_bar"] as? [String: Any] ?? [:]
    }

    private func surface(_ state: QAState?) -> String { keyBar(state)["surface"] as? String ?? "" }
    private func layout(_ state: QAState?) -> String { keyBar(state)["layout"] as? String ?? "" }
    private func placement(_ state: QAState?) -> String { keyBar(state)["placement"] as? String ?? "" }
    private func latch(_ state: QAState?) -> [String] { keyBar(state)["latch"] as? [String] ?? [] }
    private func items(_ state: QAState?) -> Int { keyBar(state)["items"] as? Int ?? -1 }
    /// The terminal's composition: `key_bar` has it on this branch; `input_mode.marked` (#139) is
    /// the same text on origin/main too.
    private func composition(_ state: QAState?) -> String {
        keyBar(state)["composition"] as? String
            ?? (state?.raw["input_mode"] as? [String: Any])?["marked"] as? String ?? ""
    }
    private func marked(_ state: QAState?) -> Bool {
        keyBar(state)["marked"] as? Bool ?? !composition(state).isEmpty
    }
    private func language(_ state: QAState?) -> String { keyBar(state)["language"] as? String ?? "" }

    /// The keyboard's language: the text input's (qa.state) where the app reports it, else the
    /// Japanese keyboard's own punctuation keys (origin/main reports no language).
    private func keyboardLanguage(_ app: XCUIApplication, _ qa: QAAx) -> String {
        let reported = language(qa.read())
        if !reported.isEmpty { return reported }
        let keys = app.keyboards.keys
        return keys["、"].exists || keys["。"].exists || keys["空白"].exists ? "ja" : "en"
    }

    private func rect(_ state: QAState?, _ key: String) -> CGRect? {
        guard let values = keyBar(state)[key] as? [Double], values.count == 4 else { return nil }
        return CGRect(x: values[0], y: values[1], width: values[2], height: values[3])
    }

    private func peerKeys(_ state: QAState?) -> [String] {
        (state?.raw["peer"] as? [String: Any])?["keys"] as? [String] ?? []
    }

    /// Runs one check of a state; a timeout is recorded as a failure and the next check runs,
    /// so every state is still shown and photographed (origin/main has no arrow key at all).
    private func check(_ name: String, _ body: () throws -> Void) {
        do {
            try body()
        } catch {
            XCTFail("\(name): \(error)")
        }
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

    /// UIKit's button (or menu entry) with herdr-uikit's identifier, or its label.
    private func barButton(_ app: XCUIApplication, _ id: String, label: String) -> XCUIElement {
        let byId = app.descendants(matching: .any).matching(identifier: id).firstMatch
        if byId.exists { return byId }
        return app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    private func tapBar(_ app: XCUIApplication, _ id: String, label: String, _ step: String) {
        let button = barButton(app, id, label: label)
        let found = button.waitForExistence(timeout: 5)
        print("KBAR \(step) \(id) exists=\(found) frame=\(found ? NSCoder.string(for: button.frame) : "-") hittable=\(found && button.isHittable)")
        XCTAssertTrue(found && button.isHittable, "\(step): \(id) is on the keyboard")
        if found { button.tap() }
    }

    private func softwareKey(_ app: XCUIApplication, _ label: String) -> XCUIElement {
        let keys = app.keyboards.keys
        if keys[label].exists { return keys[label] }
        let buttons = app.keyboards.buttons
        if buttons[label].exists { return buttons[label] }
        return keys[label.uppercased()]
    }

    private func softwareLetter(_ app: XCUIApplication, _ letter: String) {
        let key = softwareKey(app, letter)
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

    private var orientation: UIDeviceOrientation {
        kbarParameters["KBAR_ORIENTATION"] == "landscape" ? .landscapeLeft : .portrait
    }

    /// `<device>-<p|l>`, the screenshots' prefix.
    private var shotPrefix: String {
        "\(kbarParameters["KBAR_DEVICE"] ?? "dev")-\(orientation == .portrait ? "p" : "l")"
    }

    private func launchKeyboard(_ app: XCUIApplication, _ qa: QAAx, _ environment: [String: String],
                                _ step: String, orientation launchOrientation: UIDeviceOrientation? = nil) throws {
        app.terminate()
        app.launchEnvironment = environment
        XCUIDevice.shared.orientation = launchOrientation ?? orientation
        app.launch()
        try waitTerminal(qa, "\(step): the wire-peer terminal is connected")
        // Near the terminal's top right: a keyboard left floating by the last launch sits over
        // its centre.
        try qa.press(QAIds.terminalInput, at: CGVector(dx: 0.9, dy: 0.1), effect: 10,
                     what: "\(step): the software keyboard is up") {
            $0.keyboardUp || ["floating", "undocked"].contains(self.placement($0))
        }
    }

    /// The layout a docked keyboard gets in this window (#276 layout D).
    private func dockedLayout(_ app: XCUIApplication) -> String {
        app.windows.firstMatch.frame.height < 800 ? "bar" : "row"
    }

    /// Taps the keyboard's globe key until the input language starts with `prefix`.
    private func switchLanguage(_ app: XCUIApplication, _ qa: QAAx, _ prefix: String) {
        for attempt in 0..<5 {
            if keyboardLanguage(app, qa).hasPrefix(prefix) { return }
            let globe = softwareKey(app, "Next keyboard")
            print("KBAR language attempt \(attempt) now=\(keyboardLanguage(app, qa)) globe=\(globe.exists)")
            if globe.exists { globe.tap() }
            sleep(1)
        }
        let labels = app.keyboards.keys.allElementsBoundByIndex.prefix(40).map(\.label)
        print("KBAR language keys=\(labels)")
        XCTAssertTrue(keyboardLanguage(app, qa).hasPrefix(prefix), "the keyboard's language is \(prefix)")
    }

    private struct KeyFrame {
        let id: String
        let frame: CGRect
        let selected: Bool
    }

    /// Every `key-bar-` element UIKit shows, once per identifier, from one snapshot of the tree.
    private func keyFrames(_ app: XCUIApplication) -> [KeyFrame] {
        guard let root = try? app.snapshot() else { return [] }
        var seen = Set<String>()
        var keys: [KeyFrame] = []
        func walk(_ node: XCUIElementSnapshot) {
            let id = node.identifier
            if id.hasPrefix("key-bar-"), !node.frame.isEmpty, !seen.contains(id) {
                seen.insert(id)
                keys.append(KeyFrame(id: id, frame: node.frame, selected: node.isSelected))
            }
            node.children.forEach(walk)
        }
        walk(root)
        return keys.sorted { $0.frame.minX < $1.frame.minX }
    }

    /// The accessory row's frame, when UIKit shows it.
    private func rowFrame(_ app: XCUIApplication) -> CGRect? {
        let row = app.descendants(matching: .any).matching(identifier: "herdr-keyboard-accessory").firstMatch
        return row.exists ? row.frame : nil
    }

    /// The layout checks of one state: the keys and their frames, the terminal's height, and the
    /// status bar and terminal above the keys.
    @discardableResult
    private func checkKeys(_ app: XCUIApplication, _ qa: QAAx, _ step: String, layout expected: String) -> QAState? {
        let state = try? qa.waitState("\(step): the keys are on the \(expected)", timeout: 10) {
            self.surface($0) == "bar" && self.layout($0) == expected
        }
        let keys = keyFrames(app)
        let screen = app.windows.firstMatch.frame
        let keyboard = app.keyboards.firstMatch
        let row = rowFrame(app)
        print("KBAR \(step) layout=\(layout(state)) placement=\(placement(state)) screen=\(NSCoder.string(for: screen)) keyboard=\(keyboard.exists ? NSCoder.string(for: keyboard.frame) : "none") row=\(row.map { NSCoder.string(for: $0) } ?? "none")")
        for key in keys {
            print("KBAR \(step) key \(key.id) frame=\(NSCoder.string(for: key.frame)) selected=\(key.selected)")
        }
        XCTAssertEqual(layout(state), expected, "\(step): the keys' layout")
        let wanted = expected == "row" ? Self.rowKeys : Self.barKeys
        XCTAssertEqual(keys.map(\.id), wanted, "\(step): the \(expected)'s keys, left to right")
        for key in keys {
            XCTAssertGreaterThanOrEqual(key.frame.minX, 0, "\(step): \(key.id) starts on the screen")
            XCTAssertLessThanOrEqual(key.frame.maxX, screen.maxX + 0.5, "\(step): \(key.id) ends on the screen")
            XCTAssertGreaterThanOrEqual(key.frame.width, Self.minKeyWidth, "\(step): \(key.id) is wide enough to read")
        }
        for (index, key) in keys.enumerated() {
            for other in keys[(index + 1)...] {
                let overlap = key.frame.intersection(other.frame)
                XCTAssertFalse(overlap.width > 0.5 && overlap.height > 0.5,
                               "\(step): \(key.id) and \(other.id) overlap (\(NSCoder.string(for: overlap)))")
            }
        }
        if expected == "row" {
            let widths = keys.map(\.frame.width)
            if let low = widths.min(), let high = widths.max() {
                XCTAssertLessThanOrEqual(high - low, 1, "\(step): the row's keys are equally wide")
            }
        }
        // The terminal from its QA mark in the AX tree (also on origin/main, whose qa.state has
        // no rectangles); the status bar from qa.state where it has them.
        let mark = app.descendants(matching: .any).matching(identifier: QAIds.terminalInput).firstMatch
        let terminal = mark.exists ? mark.frame : nil
        let status = rect(state, "status_bar")
        print("KBAR \(step) terminal=\(terminal.map { NSCoder.string(for: $0) } ?? "none") status=\(status.map { NSCoder.string(for: $0) } ?? "none") inset=\(keyBar(state)["inset"] ?? "-") qa_terminal=\(rect(state, "terminal").map { NSCoder.string(for: $0) } ?? "none")")
        XCTAssertNotNil(terminal, "\(step): the terminal shows (not Window too small)")
        if let terminal {
            XCTAssertGreaterThanOrEqual(Double(terminal.height), Self.terminalMinHeight,
                                        "\(step): the terminal keeps its minimum height")
        }
        if let top = keys.map(\.frame.minY).min() {
            if let terminal {
                XCTAssertLessThanOrEqual(terminal.maxY, top + 0.5, "\(step): the keys leave the terminal uncovered")
            }
            if let status {
                XCTAssertLessThanOrEqual(status.maxY, top + 0.5, "\(step): the keys leave the status bar uncovered")
            }
        }
        if let terminal, let status {
            XCTAssertLessThanOrEqual(terminal.maxY, status.minY + 0.5, "\(step): the terminal ends above the status bar")
        }
        return state
    }

    /// ctrl latches, drawn selected, and then c sends Control-C.
    private func controlC(_ app: XCUIApplication, _ qa: QAAx, _ step: String) throws {
        tapBar(app, "key-bar-ctrl", label: "Control", step)
        try qa.waitState("\(step): ctrl latched", timeout: 5) { self.latch($0) == ["ctrl"] }
        let ctrl = keyFrames(app).first { $0.id == "key-bar-ctrl" }
        print("KBAR \(step) ctrl selected=\(ctrl?.selected ?? false)")
        XCTAssertEqual(ctrl?.selected, true, "\(step): the latched ctrl is drawn selected")
        softwareLetter(app, "c")
        try qa.waitState("\(step): ctrl then c sends Control-C", timeout: 10) {
            self.peerKeys($0).last == "Char('c')/2" && self.latch($0).isEmpty
        }
    }

    /// Flicks from the arrow key's centre out of each side send that arrow; a hold repeats.
    private func flickArrows(_ app: XCUIApplication, _ qa: QAAx, _ step: String) throws {
        let arrows = barButton(app, "key-bar-arrows", label: "Arrow keys")
        guard arrows.waitForExistence(timeout: 5) else {
            XCTFail("\(step): the arrow key is on the keyboard")
            return
        }
        print("KBAR \(step) arrows frame=\(NSCoder.string(for: arrows.frame))")
        let centre = arrows.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        for (name, dx, dy) in [("Up", 0.5, -0.8), ("Down", 0.5, 1.8), ("Left", -0.8, 0.5), ("Right", 1.8, 0.5)] {
            let before = try qa.waitState("\(step): before \(name)", timeout: 5) { _ in true }.peerInputs
            let end = arrows.coordinate(withNormalizedOffset: CGVector(dx: dx, dy: dy))
            centre.press(forDuration: 0.05, thenDragTo: end, withVelocity: .fast, thenHoldForDuration: 0)
            let sent = try qa.waitState("\(step): a flick sends \(name)", timeout: 5) {
                $0.peerInputs > before && self.peerKeys($0).last == "\(name)/0"
            }
            print("KBAR \(step) flick \(name) inputs=\(sent.peerInputs - before) keys=\(peerKeys(sent).suffix(3))")
        }
        // A tap on the key's upper part is up, from where the finger lands.
        let before = try qa.waitState("\(step): before the tap", timeout: 5) { _ in true }.peerInputs
        arrows.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.05)).tap()
        try qa.waitState("\(step): a tap on the upper part sends Up", timeout: 5) {
            $0.peerInputs > before && self.peerKeys($0).last == "Up/0"
        }
        // Held 1.6 s: the first repeat at 0.5 s, then every 0.1 s.
        let held = try qa.waitState("\(step): before the hold", timeout: 5) { _ in true }
        let inputs = held.peerInputs
        let keys = peerKeys(held).count
        arrows.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)).press(forDuration: 1.6)
        let repeated = try qa.waitState("\(step): a held arrow repeats", timeout: 5) {
            $0.peerInputs - inputs >= 4 && self.peerKeys($0).last == "Left/0"
        }
        let added = peerKeys(repeated).suffix(max(0, min(24, peerKeys(repeated).count - keys + 4)))
        print("KBAR \(step) hold inputs=\(repeated.peerInputs - inputs) keys=\(added)")
    }

    /// In Japanese, esc and the arrow key leave a composition as it was, and send nothing to the
    /// terminal while it lasts (device check K7); esc reaches it once the composition ended.
    private func composeAcrossKeys(_ app: XCUIApplication, _ qa: QAAx, _ step: String) throws {
        for letter in ["r", "e", "i", "a", "u", "t", "o"] { softwareLetter(app, letter) }
        let composing = try qa.waitState("\(step): composing", timeout: 8) {
            self.marked($0) && self.composition($0).count >= 3
        }
        let text = composition(composing)
        let inputs = composing.peerInputs
        print("KBAR \(step) composition=\(text) inputs=\(inputs)")
        report(qa, "\(shotPrefix)-ja-cand")
        checkKeys(app, qa, "\(step) with candidates", layout: dockedLayout(app))
        tapBar(app, "key-bar-esc", label: "Escape", step)
        let arrows = barButton(app, "key-bar-arrows", label: "Arrow keys")
        if arrows.exists {
            arrows.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
                .press(forDuration: 0.05, thenDragTo: arrows.coordinate(withNormalizedOffset: CGVector(dx: 1.8, dy: 0.5)),
                       withVelocity: .fast, thenHoldForDuration: 0)
        } else {
            XCTFail("\(step): the arrow key is on the keyboard")
        }
        sleep(1)
        let after = try qa.waitState("\(step): after esc and the arrow key", timeout: 5) { _ in true }
        print("KBAR \(step) after keys composition=\(composition(after)) marked=\(marked(after)) inputs=\(after.peerInputs)")
        XCTAssertEqual(composition(after), text, "\(step): the composition is as it was")
        XCTAssertTrue(marked(after), "\(step): the composition is still marked")
        XCTAssertEqual(after.peerInputs, inputs, "\(step): no key reached the terminal during the composition")
        for _ in 0..<12 { softwareKey(app, "delete").tap() }
        try qa.waitState("\(step): the composition ended", timeout: 8) { self.composition($0).isEmpty && !self.marked($0) }
        tapBar(app, "key-bar-esc", label: "Escape", "\(step) after")
        try qa.waitState("\(step): esc reaches the terminal after the composition", timeout: 5) {
            self.peerKeys($0).last == "Esc/0"
        }
    }

    func testKeyboardBarStates() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        let states = (kbarParameters["KBAR_STATES"] ?? "en,ja,float").split(separator: ",").map(String.init)
        try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "docked")
        dockKeyboard(app, qa, "docked")
        let docked = dockedLayout(app)
        print("KBAR states=\(states) orientation=\(shotPrefix) docked layout=\(docked)")

        // The states in the order asked for (a launch after a turned one is a case of its own).
        for state in states {
            switch state {
            case "en":
                switchLanguage(app, qa, "en")
                report(qa, "\(shotPrefix)-en")
                checkKeys(app, qa, "en", layout: docked)
                check("en: ctrl then c") { try controlC(app, qa, "en") }
                check("en: the arrow key") { try flickArrows(app, qa, "en") }
                // The … menu: Paste, the Herdr prefix, | ~ / - (and on the bar the symbols, Hide).
                check("menu") {
                    let inputs = (try qa.waitState("menu: peer inputs", timeout: 5) { _ in true }).peerInputs
                    tapBar(app, "key-bar-more", label: "More keys", "menu")
                    let pipe = barButton(app, "key-bar-pipe", label: "Vertical bar")
                    let opened = pipe.waitForExistence(timeout: 5)
                    print("KBAR menu pipe exists=\(opened)")
                    save("kbar-\(shotPrefix)-menu")
                    XCTAssertTrue(opened, "menu: the … menu lists Vertical bar")
                    if opened { pipe.tap() }
                    try qa.waitState("menu: Vertical bar reaches the peer", timeout: 10) { $0.peerInputs > inputs }
                }

            case "ja":
                switchLanguage(app, qa, "ja")
                report(qa, "\(shotPrefix)-ja-empty")
                checkKeys(app, qa, "ja", layout: docked)
                check("ja: the arrow key") { try flickArrows(app, qa, "ja") }
                check("ja: the composition") { try composeAcrossKeys(app, qa, "ja") }
                switchLanguage(app, qa, "en")
                report(qa, "\(shotPrefix)-en2")
                checkKeys(app, qa, "en2", layout: docked)
                check("en2: ctrl then c") { try controlC(app, qa, "en2") }
                check("en2: the arrow key") { try flickArrows(app, qa, "en2") }

            case "float":
                app.keyboards.firstMatch.pinch(withScale: 0.4, velocity: -1.5)
                sleep(2)
                check("floating: the keyboard floats") {
                    try qa.waitState("floating: the keyboard floats", timeout: 10) { self.placement($0) == "floating" }
                }
                report(qa, "\(shotPrefix)-float")
                checkKeys(app, qa, "floating", layout: "row")
                if let row = rowFrame(app) {
                    let screen = app.windows.firstMatch.frame
                    XCTAssertLessThanOrEqual(abs(row.maxY - screen.maxY), 1, "floating: the row is at the screen's bottom")
                }
                check("floating: ctrl then c") { try controlC(app, qa, "floating") }
                check("floating: the arrow key") { try flickArrows(app, qa, "floating") }
                // Leave the Simulator's keyboard docked for the next test.
                try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "redock")
                dockKeyboard(app, qa, "redock")

            case "rotate":
                // Optional, not in the default states: an iPad mini turned with the keyboard up
                // (device check LD8). Portrait has the row, landscape the bar, and each should take
                // presses after the switch. A diagnostic only: on the iPadOS 27.2 Simulator,
                // XCUIDevice's turn with the keyboard up sometimes dismissed the keyboard (runs r10,
                // r17) or left the bar without items (r15), so it proves nothing either way.
                try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "rotate", orientation: .portrait)
                dockKeyboard(app, qa, "rotate")
                checkKeys(app, qa, "rotate portrait", layout: "row")
                XCUIDevice.shared.orientation = .landscapeLeft
                sleep(2)
                report(qa, "\(shotPrefix)-rotate-landscape")
                checkKeys(app, qa, "rotate landscape", layout: dockedLayout(app))
                check("rotate landscape: ctrl then c") { try controlC(app, qa, "rotate landscape") }
                check("rotate landscape: the arrow key") { try flickArrows(app, qa, "rotate landscape") }
                XCUIDevice.shared.orientation = .portrait
                sleep(2)
                report(qa, "\(shotPrefix)-rotate-portrait")
                checkKeys(app, qa, "rotate back", layout: dockedLayout(app))
                check("rotate back: ctrl then c") { try controlC(app, qa, "rotate back") }
                XCUIDevice.shared.orientation = orientation

            case "split":
                // The Simulator-only split (#277): docked 2 s, split 10 s, unsplit 6 s, docked again.
                var environment = Self.keyboardBarEnvironment
                environment["YEBISU_QA_SPLIT_INSET"] = "1"
                // No pinch to dock here: the split comes 2 s after a docked keyboard, and a pinch
                // would spend its 10 s (run r23).
                try launchKeyboard(app, qa, environment, "split")
                try qa.waitState("split: the keyboard is undocked", timeout: 20) { self.placement($0) == "undocked" }
                sleep(1)
                report(qa, "\(shotPrefix)-split")
                checkKeys(app, qa, "split", layout: "row")
                let keyboard = app.keyboards.firstMatch
                if let status = rect(qa.read(), "status_bar"), keyboard.exists {
                    XCTAssertLessThanOrEqual(status.maxY, keyboard.frame.minY + 0.5, "split: the keyboard leaves the status bar uncovered")
                }
                check("split: ctrl then c") { try controlC(app, qa, "split") }
                // Logs each sample on the way back (unsplit, then docked) for herdr-uikit's
                // NEAR_BOTTOM_GAP; nothing is asserted on them.
                var seen = Set<String>()
                _ = try? qa.waitState("split: docked again", timeout: 25) { state in
                    let sample = self.keyBar(state)["sample"] as? String ?? ""
                    let inset = self.keyBar(state)["inset"].map { "\($0)" } ?? "-"
                    if seen.insert(sample).inserted {
                        print("KBAR split then placement=\(self.placement(state)) inset=\(inset) sample=\(sample)")
                    }
                    return self.placement(state) == "docked"
                }
                dockKeyboard(app, qa, "split redock")

            case "relaunch":
                // A launch in this orientation right after the device was turned the other way.
                try launchKeyboard(app, qa, Self.keyboardBarEnvironment, "relaunch")
                dockKeyboard(app, qa, "relaunch")
            default:
                XCTFail("unknown state \(state)")
            }
        }
        report(qa, "\(shotPrefix)-redocked")
        XCTAssertEqual(app.state, .runningForeground)
    }

    /// Negative control: a hardware keyboard alone (CoreSimulator reports one unless the launch
    /// opts out with YEBISU_QA_KEY_BAND_SOFTWARE_ONLY) shows no keys on the row or the bar.
    func testKeyboardBarHardwareOnly() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var environment = Self.keyboardBarEnvironment
        environment.removeValue(forKey: "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY")
        app.terminate()
        app.launchEnvironment = environment
        XCUIDevice.shared.orientation = orientation
        app.launch()
        try waitTerminal(qa, "hardware: the wire-peer terminal is connected")
        _ = try? qa.press(QAIds.terminalInput, effect: 5, what: "hardware: the terminal takes input") { _ in true }
        let state = try qa.waitState("hardware: no keys anywhere", timeout: 10) {
            self.surface($0) == "none" && self.items($0) == 0
        }
        sleep(1)
        print("KBAR hardware items=\(items(state)) surface=\(surface(state))")
        report(qa, "\(shotPrefix)-hw")
        let keys = keyFrames(app)
        print("KBAR hardware keys=\(keys.map(\.id)) row=\(rowFrame(app).map { NSCoder.string(for: $0) } ?? "none")")
        XCTAssertEqual(keys.map(\.id), [], "hardware: no yebisu keys on the row or the bar")
        XCTAssertNil(rowFrame(app), "hardware: no accessory row")
    }
}
