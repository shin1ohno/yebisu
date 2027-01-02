import Foundation
import XCTest

/// The guided device session's card as `qa.state.check` tells it (crates/yebisu/src/device_check/view_qa.rs).
struct SessionCard {
    let raw: [String: Any]

    /// nil while the app shows no card.
    init?(_ state: QAState?) {
        guard let raw = state?.raw["check"] as? [String: Any] else { return nil }
        self.raw = raw
    }

    /// `start`, `paused`, `setup`, `step` or `summary`.
    var page: String { raw["page"] as? String ?? "" }
    /// Whether the start page's buttons work yet.
    var ready: Bool { raw["ready"] as? Bool ?? false }
    var gesture: String { raw["gesture"] as? String ?? "" }
    /// The stage, which every gesture's id begins with.
    var stage: String { gesture.split(separator: ".").first.map(String.init) ?? "" }
    /// `preparing`, `open`, `settled`, `failed`, `unsettled` or `broken`.
    var turn: String { raw["turn"] as? String ?? "" }
    var pill: Bool { raw["pill"] as? Bool ?? false }
    /// A gesture of the app, which ends without a hand.
    var alone: Bool { raw["alone"] as? Bool ?? false }
    /// The list of reasons is open.
    var reasons: Bool { raw["reasons"] as? Bool ?? false }
    /// It looks like this for so long that a tap on it counts.
    var read: Bool { raw["read"] as? Bool ?? false }

    /// `card` or `body` (its part that scrolls) in window points.
    func rect(_ key: String) -> CGRect? {
        guard let values = raw[key] as? [Double], values.count == 4 else { return nil }
        return CGRect(x: values[0], y: values[1], width: values[2], height: values[3])
    }

    /// The practice host's rows with text, without those under the card: no eye sees them.
    var rows: [String] {
        let card = rect("card") ?? .zero
        return (raw["rows"] as? [[Any]] ?? []).compactMap { row in
            guard row.count == 3, let text = row[0] as? String, let top = row[1] as? Double, let bottom = row[2] as? Double,
                  CGFloat(top) >= card.maxY || CGFloat(bottom) <= card.minY else { return nil }
            return text
        }
    }

    private var asks: [[String: Any]] { raw["asks"] as? [[String: Any]] ?? [] }

    func answered(_ question: String) -> Bool {
        asks.contains { $0["id"] as? String == question && $0["answered"] as? Bool == true }
    }
    var allAnswered: Bool { asks.allSatisfy { $0["answered"] as? Bool == true } }

    /// Where `choice` stands when the choices of all questions are counted through, as the card marks them.
    func place(_ question: String, _ choice: String) -> Int? {
        var before = 0
        for ask in asks {
            let choices = ask["choices"] as? [String] ?? []
            if ask["id"] as? String == question { return choices.firstIndex(of: choice).map { before + $0 } }
            before += choices.count
        }
        return nil
    }
}

/// The hand of `testDeviceSession`: it presses the card by QA identifier and confirms by `qa.state`, types
/// hardware keys, and writes down where the session stood at each step. scripts/ios/session-check.py judges
/// these steps with the session's own record; nothing here does. Simulator input proves nothing about a real
/// keyboard, a real input method or a real finger.
final class DeviceSessionHand {
    struct Stuck: Error, CustomStringConvertible {
        let description: String
    }

    let app: XCUIApplication
    let qa: QAAx
    private let test: SmokeQA
    private var steps: [[String: Any]] = []
    /// The keys struck since the last step.
    private var struck: [String] = []
    /// When a key was struck last. Between two keys the Simulator has no hardware keyboard, so about 1.2 s after
    /// one its software keyboard slides up again and lifts the card: a finger has to wait for that.
    private var lastKey = Date.distantPast
    private static let keyboardIsBack: TimeInterval = 2

    init(_ app: XCUIApplication, test: SmokeQA) {
        self.app = app
        self.test = test
        // Presses are aimed at the frames the app painted (QAAx.coordinate).
        qa = QAAx(app, useWindowFrames: true)
    }

    // MARK: What is kept

    /// Writes down where the session stands, as one `DEVICE_SESSION_STEP {json}` line, and takes a picture.
    @discardableResult
    func note(_ step: String, _ extra: [String: Any] = [:]) -> SessionCard? {
        let state = qa.read()
        // A dot in an attachment's name would look like its extension.
        let picture = String(format: "session-%03ld-", steps.count + 1) + step.replacingOccurrences(of: ".", with: "-")
        var record: [String: Any] = ["step": step, "picture": picture, "time": Date().timeIntervalSince1970,
                                     "app": Int(app.state.rawValue), "keys": struck]
        for key in ["check", "input_mode", "key_bar", "viewport", "keyboard", "active", "connected", "screen", "sheet",
                    "pane", "launch", "input", "presses"] {
            record[key] = state?.raw[key] ?? NSNull()
        }
        for (key, value) in extra { record[key] = value }
        struck = []
        steps.append(record)
        print("DEVICE_SESSION_STEP " + Self.json(record))
        test.save(picture)
        return SessionCard(state)
    }

    /// Keeps the steps beside their pictures too: a line of a job log can be cut.
    func keepSteps() {
        let attachment = XCTAttachment(data: Data(Self.json(steps).utf8), uniformTypeIdentifier: "public.json")
        attachment.name = "session-steps"
        attachment.lifetime = .keepAlways
        test.add(attachment)
    }

    private static func json(_ value: Any) -> String {
        guard let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return "{}" }
        return String(data: data, encoding: .utf8) ?? "{}"
    }

    // MARK: The card

    @discardableResult
    func wait(_ what: String, timeout: TimeInterval = 10, _ holds: @escaping (SessionCard) -> Bool) throws -> SessionCard {
        let state = try qa.waitState(what, timeout: timeout) { SessionCard($0).map(holds) ?? false }
        return try XCTUnwrap(SessionCard(state), what)
    }

    /// The card was there long enough to be read, and no keyboard is about to lift it.
    func liesStill(_ when: String) throws {
        let quiet = lastKey + Self.keyboardIsBack
        try wait("a card that is read and lies still, \(when)") { $0.read && Date() > quiet }
    }

    /// Presses a control of the card and waits for what it does to the card (nil: no card is left).
    func press(_ id: String, what: String, until: @escaping (SessionCard?) -> Bool) throws {
        try liesStill("before \(id)")
        try qa.press(id, effect: 10, what: what) { until(SessionCard($0)) }
    }

    /// Starts the app as its session build starts on the iPad, up to a start page that takes touches. Only the
    /// QA layer is added, and YEBISU_P2_OBSERVE, which keeps the app's stderr and input receipts.
    func launch() throws {
        app.launchEnvironment = ["YEBISU_QA_AX": "1", "YEBISU_QA_AX_FRAMES": "1", "YEBISU_P2_OBSERVE": "1"]
        app.launch()
        try wait("the session's start page", timeout: 90) { $0.page == "start" && $0.ready }
        try qa.touchReady(DeviceSessionIds.about, what: "the session's start page")
    }

    /// The next card that waits for a hand: a stage's setup page, the owner's turn, or the end. An act of the
    /// app may take 20 s before it is given up, and then the card says so (`broken`).
    /// A gesture of the app is left to end by itself: nothing is pressed while it checks. It may take 90 s and 10 s
    /// more for its last answer.
    func next() throws -> SessionCard {
        func waits(_ card: SessionCard) -> Bool {
            card.page == "setup" || card.page == "summary" || (card.page == "step" && (card.alone || card.turn != "preparing"))
        }
        var card = try wait("the next card", timeout: 60, waits)
        while card.page == "step" && card.alone {
            let own = card.gesture
            card = try wait("\(own) ends by itself", timeout: 125) { waits($0) && ($0.page != "step" || $0.gesture != own) }
        }
        return card
    }

    /// Ends `gesture`. One that was seen whole closes by itself; a wrong one is kept as it is; for every other
    /// one the card hears that it cannot be done here.
    func leave(_ gesture: String, seen: Bool) throws {
        func moved(_ card: SessionCard?) -> Bool { card.map { $0.page != "step" || $0.gesture != gesture } ?? false }
        if seen {
            // Silence settles what is still open after 4 s, and a gesture stays for its quiet time after that.
            _ = try? wait("\(gesture) closes by itself or is wrong", timeout: 12) { moved($0) || $0.turn == "failed" }
        }
        guard let card = note("\(gesture)-end"), !moved(card) else { return }
        try unfold()
        if ["failed", "unsettled", "broken"].contains(card.turn) {
            return try press(DeviceSessionIds.keep, what: "\(gesture) is kept as it is", until: moved)
        }
        try press(DeviceSessionIds.cannot, what: "the reasons are shown") { $0?.reasons == true }
        note("\(gesture)-reasons")
        try press(DeviceSessionIds.reason2, what: "\(gesture) cannot be done here", until: moved)
    }

    /// A stage nobody here can play.
    func skipStage(_ card: SessionCard) throws {
        try press(DeviceSessionIds.skipStage, what: "the reasons are shown") { $0?.reasons == true }
        try press(DeviceSessionIds.reason2, what: "stage \(card.stage) cannot be done here") {
            $0.map { $0.page != "setup" || $0.stage != card.stage } ?? false
        }
    }

    private func unfold() throws {
        guard SessionCard(qa.read())?.pill == true else { return }
        try press(DeviceSessionIds.pill, what: "the card is open") { $0?.pill == false }
    }

    /// Answers a question of the card; a choice out of sight is moved into it first.
    func answer(_ gesture: String, _ question: String, _ choice: String) throws {
        try unfold()
        let card = try wait("the card of \(gesture)") { $0.gesture == gesture }
        guard let place = card.place(question, choice), DeviceSessionIds.choices.indices.contains(place) else {
            throw Stuck(description: "\(gesture): no marked choice \(choice) for \(question)")
        }
        let id = DeviceSessionIds.choices[place]
        // What is in sight now may lie under the keyboard once that is back.
        try liesStill("before \(id) is moved into sight")
        try reveal(id)
        // The answer may be the last thing a gesture waited for.
        try press(id, what: "\(question) is answered") { $0.map { $0.gesture != gesture || $0.answered(question) } ?? false }
    }

    /// Moves the card's text with a finger until all of `id` is in its part that scrolls.
    private func reveal(_ id: String) throws {
        for _ in 0..<10 {
            let state = try qa.waitState("the place of \(id) on the card") {
                $0.windowFrame(id) != nil && SessionCard($0)?.rect("body") != nil
            }
            let control = try XCTUnwrap(state.windowFrame(id))
            let body = try XCTUnwrap(SessionCard(state)?.rect("body"))
            let away = control.maxY > body.maxY ? body.maxY - control.maxY : max(0, body.minY - control.minY)
            if away == 0 { return }
            // Under 8 points a pan is still a tap.
            let by = max(-body.height * 0.4, min(body.height * 0.4, away < 0 ? min(away, -30) : max(away, 30)))
            let from = point(CGPoint(x: body.midX, y: body.midY))
            // Held still at the end, so nothing coasts.
            from.press(forDuration: 0.05, thenDragTo: from.withOffset(CGVector(dx: 0, dy: by)),
                       withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        }
        throw Stuck(description: "\(id) stays out of sight on the card")
    }

    private func point(_ place: CGPoint) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: place.x, dy: place.y))
    }

    /// Shrinks the card to its pill, opens it and asks it to the other edge. It goes there only when that
    /// hides no row with the cursor, so only the first two have an effect to wait for.
    func handleCard(_ gesture: String) throws {
        note("\(gesture)-card-before")
        try press(DeviceSessionIds.shrink, what: "the card is a pill") { $0?.pill == true }
        note("\(gesture)-card-pill")
        try press(DeviceSessionIds.pill, what: "the card is open") { $0?.pill == false }
        try wait("a card that is read, before it moves") { $0.read }
        try qa.press(DeviceSessionIds.move)
        note("\(gesture)-card-after")
    }

    // MARK: The iPad

    /// One tap on the terminal, in the larger part that the card leaves free.
    func tapTerminal() throws {
        let state = try qa.waitState("the places of the terminal and the card") {
            $0.windowFrame(QAIds.terminalInput) != nil && SessionCard($0)?.rect("card") != nil
        }
        let terminal = try XCTUnwrap(state.windowFrame(QAIds.terminalInput))
        let card = try XCTUnwrap(SessionCard(state)?.rect("card"))
        let above = card.minY - terminal.minY, below = terminal.maxY - card.maxY
        let y = above >= below ? terminal.minY + above / 2 : card.maxY + below / 2
        try qa.press(QAIds.terminalInput, at: CGVector(dx: 0.5, dy: (y - terminal.minY) / terminal.height))
        try attachKeyboard()
    }

    /// The Simulator takes its hardware keyboard for attached once a key of it was struck; Shift types nothing.
    func attachKeyboard() throws {
        app.typeKey(XCUIKeyboardKey.shift.rawValue, modifierFlags: [])
        lastKey = Date()
        _ = try? qa.waitState("the software keyboard is down", timeout: 5) { !$0.keyboardUp }
    }

    /// UIKit gives the key that takes the software keyboard down to no text input, so an owner's first key must
    /// not be that one.
    func readyToType() throws {
        if qa.read()?.keyboardUp == true { try attachKeyboard() }
    }

    /// One key of the hardware keyboard, down and up. XCUITest has no way to hold one.
    func strike(_ key: String, _ flags: XCUIElement.KeyModifierFlags = [], as name: String) {
        app.typeKey(key, modifierFlags: flags)
        lastKey = Date()
        struck.append(name)
    }

    func strike(_ key: XCUIKeyboardKey, as name: String) {
        strike(key.rawValue, as: name)
    }

    /// Backspace, Return or Escape. XCUITest's `typeKey` does not bring these three to the app (run 53139560115;
    /// herdr-uikit docs/native-search.md says so of Escape). Its `typeText` brings Backspace and Return, as the
    /// software keyboard would, and Escape not either (run 53176328731); the oracle counts that as out of reach.
    func typeSpecial(_ key: XCUIKeyboardKey, as name: String) {
        app.typeText(key.rawValue)
        struck.append("typed-" + name)
    }

    /// Types `text` key by key on a US keyboard, which is the Simulator's.
    func type(_ text: String) {
        let shifted: [Character: String] = ["(": "9", ")": "0", "?": "/"]
        for letter in text {
            if let key = shifted[letter] {
                strike(key, .shift, as: String(letter))
            } else if letter.isUppercase {
                strike(letter.lowercased(), .shift, as: String(letter))
            } else {
                strike(String(letter), as: letter == " " ? "space" : String(letter))
            }
        }
    }

    /// To the Home Screen and back, in the middle of `gesture`.
    func visitHome(_ gesture: String) throws {
        note("home-before")
        try test.leaveForeground(app, qa, "the Home Screen in \(gesture)")
        app.activate()
        try test.requireState(app, [.runningForeground], "back from the Home Screen in \(gesture)")
        try qa.waitState("the card of \(gesture) after the Home Screen", timeout: 30) {
            $0.active && SessionCard($0)?.gesture == gesture
        }
        note("home-after")
    }

    /// Closes the app the way an owner does, from the Home Screen, and goes on with the session. Its steps are
    /// named after `name`.
    func relaunch(_ gesture: String, as name: String = "relaunch") throws {
        note("\(name)-before")
        try test.leaveForeground(app, qa, "the Home Screen before the relaunch")
        app.terminate()
        try launch()
        note("\(name)-start")
        try press(DeviceSessionIds.goOn, what: "the session goes on at the setup page of \(gesture)") {
            $0?.page == "setup" && $0?.gesture == gesture
        }
        note("\(name)-after")
    }

    /// Waits for what an eye would wait for; an eye that waits in vain looks at what is there.
    func look(_ what: String, timeout: TimeInterval = 8, _ holds: @escaping (SessionCard) -> Bool) -> SessionCard? {
        (try? wait(what, timeout: timeout, holds)) ?? SessionCard(qa.read())
    }

    /// The marked text that the terminal holds.
    func marked(_ state: QAState?) -> String {
        (state?.raw["input_mode"] as? [String: Any])?["marked"] as? String ?? ""
    }

    private func sourceShown(_ state: QAState?) -> Int {
        let mode = state?.raw["input_mode"] as? [String: Any]
        return (mode?["shown"] as? [String: Any])?["count"] as? Int ?? 0
    }

    /// Switches the input source until a typed letter is composed, as SmokeQA+InputMode does (T-IM-S4).
    /// session-check.py gave the Simulator its Japanese input source. False when nothing composes.
    func switchToJapanese() -> Bool {
        for attempt in 1...6 {
            let before = sourceShown(qa.read())
            app.typeKey(" ", modifierFlags: .control)
            _ = try? qa.waitState("input source switch \(attempt)", timeout: 4) { self.sourceShown($0) > before }
            app.typeKey("n", modifierFlags: [])
            let composes = (try? qa.waitState("a typed n is composed", timeout: 3) { !self.marked($0).isEmpty }) != nil
            app.typeText(XCUIKeyboardKey.delete.rawValue)
            lastKey = Date()
            if composes {
                _ = try? qa.waitState("the composed n is gone", timeout: 3) { self.marked($0).isEmpty }
                return true
            }
        }
        return false
    }

    /// Types a reading, has it converted and moves to the clause `clause`, counted from 0.
    func compose(_ gesture: String, _ romaji: String, clause: Int = 0) throws {
        type(romaji)
        let typed = try qa.waitState("\(gesture): the reading is composed", timeout: 8) { !self.marked($0).isEmpty }
        strike(" ", as: "space")
        _ = try? qa.waitState("\(gesture): the reading is converted", timeout: 5) { self.marked($0) != self.marked(typed) }
        for _ in 0..<clause { strike(.rightArrow, as: "right") }
        note("\(gesture)-converted")
    }

    /// Confirms with one Return.
    func confirm(_ gesture: String) {
        typeSpecial(.return, as: "enter")
        _ = try? qa.waitState("\(gesture): nothing is composed any more", timeout: 8) { self.marked($0).isEmpty }
        note("\(gesture)-confirmed")
    }
}

/// The card's identifiers (crates/yebisu/src/qa_ax_ids.rs; qa-ax-ids-check.py ties them).
enum DeviceSessionIds {
    static let about = "qa.check.about"
    static let begin = "qa.check.begin"
    static let cannot = "qa.check.cannot"
    static let close = "qa.check.close"
    static let goOn = "qa.check.continue"
    static let keep = "qa.check.keep"
    static let move = "qa.check.move"
    static let pill = "qa.check.pill"
    static let ready = "qa.check.ready"
    static let reason2 = "qa.check.reason-2"
    static let shrink = "qa.check.shrink"
    static let skipStage = "qa.check.skip-stage"
    static let choices = [
        "qa.check.choice-1", "qa.check.choice-2", "qa.check.choice-3", "qa.check.choice-4", "qa.check.choice-5",
        "qa.check.choice-6", "qa.check.choice-7", "qa.check.choice-8", "qa.check.choice-9", "qa.check.choice-10",
    ]
}
