import XCTest

// A remote window (docs/remote-scene.md) that plays a recording of real frames instead of dialling
// a host. remote-scene-check.py makes the recording, runs this test and judges what it printed
// (REMOTE_OBS, one JSON object per step with qa.state's `remote`), the screenshots and the app's
// own records of what was sent. The test records; it judges only that each step happened. Behind
// the window is the wire-peer terminal, which must hear nothing meanwhile. A Simulator result
// proves neither real IME nor a hardware keyboard, nor a link with delay (AGENTS.md).
extension SmokeQA {
    private func remote(_ state: QAState?) -> [String: Any]? {
        state?.raw["remote"] as? [String: Any]
    }

    private func frame(_ state: QAState?) -> Int {
        remote(state)?["frame"] as? Int ?? -1
    }

    /// A note of yebisu lies over the window, the one about notifications at the start for one.
    private func noted(_ state: QAState?) -> Bool {
        remote(state)?["noted"] as? Bool != false
    }

    private func live(_ state: QAState?) -> Bool {
        remote(state)?["live"] as? Bool == true
    }

    private func record(_ qa: QAAx, _ app: XCUIApplication, _ step: String, _ extra: [String: Any] = [:]) {
        let state = qa.read()
        var line: [String: Any] = ["step": step, "remote": state?.raw["remote"] ?? NSNull(),
                                   "keyboard": state?.keyboard ?? -1, "peer_inputs": state?.peerInputs ?? -1,
                                   "window": [app.frame.width, app.frame.height]]
        for (key, value) in extra { line[key] = value }
        if let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys]),
           let text = String(data: data, encoding: .utf8) {
            print("REMOTE_OBS \(text)")
        }
        save("remote-\(step)")
    }

    /// The software keyboard comes by itself for a window that takes text, and again for a tap on a
    /// terminal or a field. It leaves the picture no room in its own size, and then no colour of it
    /// is known.
    private func putKeyboardAway(_ qa: QAAx, _ why: String) throws {
        _ = try qa.waitState("remote: \(why) brings the keyboard", timeout: 30) { $0.keyboardUp }
        try qa.press(QAIds.remoteKeyKeyboard, effect: 10, what: "remote: the keyboard is put away after \(why)") {
            !$0.keyboardUp
        }
    }

    func testRemoteScene() throws {
        guard let recording = ProcessInfo.processInfo.environment["REMOTE_SCENE_FILE"] else {
            throw XCTSkip("remote-scene-check.py names the recording")
        }
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        app.terminate()
        app.launchEnvironment = [
            "YEBISU_TERMINAL_QA": "1",
            "YEBISU_SMOKE_OBSERVE": "1",
            "YEBISU_QA_AX": "1",
            "YEBISU_QA_KEY_BAND_SOFTWARE_ONLY": "1",
            "YEBISU_REMOTE_SCENE_QA": recording,
        ]
        // The recording is wider than high, one of its pixels for one of the screen.
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        _ = try qa.waitState("remote: the first picture is on the screen", timeout: 60) { self.live($0) }
        try putKeyboardAway(qa, "a window that takes text")
        _ = try qa.waitState("remote: no note over the picture", timeout: 30) { !self.noted($0) }
        _ = try qa.settled("remote: the first picture")
        record(qa, app, "first")

        // A tap shows the next picture. (0.25, 0.4) of the picture.
        let first = frame(qa.read())
        try qa.press(QAIds.remotePicture, at: CGVector(dx: 0.25, dy: 0.4), what: "remote: a tap shows the next picture") {
            self.live($0) && self.frame($0) > first
        }
        try putKeyboardAway(qa, "a tap on a terminal")
        _ = try qa.settled("remote: the second picture")
        record(qa, app, "tapped", ["tap": [0.25, 0.4]])

        // An arrow key of the row, held: it takes the touch at its start, so GPUI sees no press.
        let second = frame(qa.read())
        let arrow = try qa.find(QAIds.remoteKeyRight)
        try qa.coordinate(arrow, id: QAIds.remoteKeyRight, at: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 1.2)
        _ = try qa.waitState("remote: a held key shows the next picture") { self.frame($0) > second }
        record(qa, app, "held")

        // An armed Control for one tap.
        try qa.press(QAIds.remoteKeyCtrl)
        try qa.press(QAIds.remotePicture, at: CGVector(dx: 0.5, dy: 0.5))
        record(qa, app, "control")
        try putKeyboardAway(qa, "another tap on a terminal")

        // The software keyboard by hand, and one letter from it.
        try qa.press(QAIds.remoteKeyKeyboard, effect: 10, what: "remote: the software keyboard is up") { $0.keyboardUp }
        record(qa, app, "keyboard")
        let letter = app.keyboards.keys["q"]
        if letter.waitForExistence(timeout: 5) { letter.tap() } else { app.typeText("q") }
        try qa.press(QAIds.remoteKeyKeyboard, effect: 10, what: "remote: the software keyboard is away") { !$0.keyboardUp }
        record(qa, app, "typed")

        // Away and back.
        try leaveForeground(app, qa, "remote: Home")
        app.activate()
        try requireState(app, [.runningForeground], "remote: back in front")
        _ = try qa.waitState("remote: the picture is live again", timeout: 60) { self.live($0) }
        record(qa, app, "returned")

        // The way back to the terminal.
        try qa.press(QAIds.remoteClose, effect: 10, what: "remote: the terminal is there again") {
            self.remote($0) == nil && $0.string("screen") == "terminal"
        }
        record(qa, app, "closed")
        XCTAssertEqual(app.state, .runningForeground)
    }
}
