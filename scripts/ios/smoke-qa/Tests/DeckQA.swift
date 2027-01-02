import XCTest

/// The answer deck (docs/answer-deck-screen.md) on nights of recorded questions, driven by
/// scripts/ios/deck-check.py. The app plays the helper itself (`YEBISU_DECK_QA`,
/// crates/yebisu/src/shell/deck/qa.rs) and writes what it drew, what was pressed and what arrived at
/// the mock host into its Documents; the driver judges those lines after the app was terminated.
///
/// The deck's buttons claim a touch when it begins, so `presses` in `qa.state` does not count them:
/// a press is confirmed by the deck's own fields (`qa.state.deck`), and sent once more only when the
/// app's input receipts prove that no touch arrived. A test names what it meant to answer in a
/// `DECK PRESS` line before it presses, from the card `qa.state` said was drawn.
///
/// A Simulator proves neither a physical finger nor a hardware keyboard nor Japanese input
/// (AGENTS.md).
final class DeckQA: XCTestCase {
    /// The question that changes while it is on the screen: deck-check.py gives it this id.
    private static let changing = "deadbeef"
    /// The question that its terminal had decided before the answer comes: a note tells of it later.
    private static let decided = "dcb9dabd"

    /// What XCTest records while an app.launch() runs, kept back by `start`.
    private var launchIssues: [XCTIssue]?

    override class func setUp() {
        super.setUp()
        _ = QAIdleGuard.missing
    }

    override func record(_ issue: XCTIssue) {
        if launchIssues == nil { return super.record(issue) }
        launchIssues?.append(issue)
    }

    override func setUpWithError() throws {
        continueAfterFailure = false
        executionTimeAllowance = 900
    }

    override func tearDown() {
        XCUIDevice.shared.orientation = .portrait
        super.tearDown()
    }

    func testDeckShotsLandscape() throws {
        try shots("landscape", .landscapeLeft)
    }

    func testDeckShotsPortrait() throws {
        try shots("portrait", .portrait)
    }

    /// A real window as narrow as iPadOS makes one, pulled in by its corner. It keeps its size for the
    /// next launch, so only `testDeckWindowTyping` runs after it. Every card that asks for words is
    /// answered without them here.
    func testDeckShotsWindow() throws {
        try shots("window", .landscapeLeft, pulled: true)
    }

    /// The owner's own words in the same narrow window, with the software keyboard: what sends them
    /// must stay in sight. On its own, so that its failure hides no other.
    func testDeckWindowTyping() throws {
        let (app, qa) = try launch("window-typing", night: "shots", .landscapeLeft)
        if try front(qa).text("class") != "narrow" { try pullIn(app, qa) }
        let deck = try front(qa)
        try reply(app, qa, deck) { self.picture(qa, "window-\($0)") }
        try wait(qa, "the words are received", timeout: 30) { $0.received == 1 }
        app.terminate()
    }

    /// The deck as wide as Split View makes a window, drawn at the left of the full one.
    func testDeckShotsCompact() throws {
        try shots("compact", .landscapeLeft, width: 375)
    }

    /// The whole built-in night with a finger, a picture of every card.
    func testDeckNightTouch() throws {
        let (app, qa) = try launch("night-touch", night: nil, .landscapeLeft)
        try night(qa, picture: true) { try self.touch(qa, $0, $1) }
        picture(qa, "landscape-night-end")
        app.terminate()
    }

    /// The same night with the hardware keys XCTest sends. Its Return key never reached the app; its
    /// line feed does, as a Return that may have been text. Where neither comes a finger takes its
    /// place. A Return of a real keyboard is not tested (deck-check.py, NOT_TESTED).
    func testDeckNightKeys() throws {
        let (app, qa) = try launch("night-keys", night: nil, .landscapeLeft)
        try night(qa, picture: false) { deck, press in
            switch press {
            case let .choice(place):
                // Return takes the suggestion where one step is enough; where it does not, the
                // number comes first.
                let digit = String(deck.choices[place].number)
                // No digit presses it; a finger does.
                if digit == "0" { return try self.tapChoice(qa, place, deck) }
                let suggested = deck.suggestedPlace == place && deck.asks != "multi" && deck.armed == nil
                if suggested && deck.answered % 2 == 0, let done = try self.returnKey(app, qa, deck), done.moved(from: deck) {
                    return done
                }
                return try self.key(app, qa, digit, deck)
            case .submit, .confirm:
                return try self.returnKey(app, qa, deck)
                    ?? self.answered(qa, press.isConfirm ? QADeckIDs.confirm : QADeckIDs.submit, deck)
            case .send: return try self.answered(qa, QADeckIDs.sendText, deck)
            case .scroll: return try self.key(app, qa, " ", deck)
            }
        }
        picture(qa, "landscape-keys-end")
        app.terminate()
    }

    /// Must pass (docs/answer-deck-screen.md, section 9): a finger goes down on a card, the card is
    /// replaced, and the finger lifts more than 500 ms later. Nothing may be written. The same long
    /// press on a card that stays must answer it, or the first part would prove nothing.
    func testDeckFingerDown() throws {
        let (app, qa) = try launch("finger-down", night: "finger-down", .landscapeLeft)
        let first = try front(qa)
        XCTAssertEqual(first.card, "a0000001", "\(first)")
        try hold(qa, QADeckIDs.choices[0], "the choice of a card that is replaced", first)
        picture(qa, "landscape-finger-down")

        // What replaced it is a card of its own.
        try pressed(qa, QADeckIDs.next, "the question's next version comes") { $0.back }
        let replaced = try front(qa, after: first.face)
        XCTAssertEqual(replaced.card, first.card, "\(replaced)")
        XCTAssertGreaterThan(replaced.version, first.version, "\(replaced)")
        say(replaced, choice: "allow", options: nil, by: "touch")
        try pressed(qa, QADeckIDs.choices[0], "a long press answers a card that stays", for: 1.5) { $0.answered == 1 }

        // The second step of two, on a card that is replaced after the first.
        let armed = try front(qa, after: replaced.face)
        XCTAssertEqual(armed.card, "a0000002", "\(armed)")
        let danger = try XCTUnwrap(armed.choices.firstIndex { $0.press == "always" }, "\(armed)")
        let step = try pressed(qa, QADeckIDs.choices[danger], "the lasting choice arms") { $0.armed != nil }
        try hold(qa, QADeckIDs.confirm, "the second step of a card that is replaced", step)
        app.terminate()
    }
}

// MARK: - One night

extension DeckQA {
    enum Press {
        /// The button at this place, from 0.
        case choice(Int)
        case submit
        case confirm
        /// The words in the field.
        case send
        /// More of what the second step would send.
        case scroll

        var isConfirm: Bool {
            if case .confirm = self { return true }
            return false
        }
    }

    /// The ways XCTest has to press Return, until one reaches the deck; empty when none does.
    private static var returns: [(name: String, press: (XCUIApplication) -> Void)] = [
        ("key", { $0.typeKey(XCUIKeyboardKey.return, modifierFlags: []) }),
        ("line feed", { $0.typeKey("\n", modifierFlags: []) }),
        ("carriage return", { $0.typeKey("\r", modifierFlags: []) }),
    ]

    /// Return, and what it did; nil when XCTest cannot press it here.
    private func returnKey(_ app: XCUIApplication, _ qa: QAAx, _ deck: QADeck) throws -> QADeck? {
        while let way = Self.returns.first {
            // Right behind a number or a tap that answered a card, Return is dropped.
            try wait(qa, "the screen takes Return", timeout: 10) { $0.takesPresses && $0.returnCounts }
            way.press(app)
            guard let arrived = try? wait(qa, "Return (\(way.name)) reaches the deck", timeout: 2, { $0.keys > deck.keys }) else {
                print("DECK RETURN \(way.name) never reached the deck")
                Self.returns.removeFirst()
                continue
            }
            usleep(200_000)
            return qa.read()?.deck ?? arrived
        }
        return nil
    }

    /// Goes on from a press that armed the answer or opened the field until the card is answered.
    private func finish(_ before: QADeck, _ first: QADeck, _ give: (QADeck, Press) throws -> QADeck) throws -> QADeck {
        var now = first
        for _ in 0..<8 where now.answered == before.answered {
            if now.phase == "typing" {
                now = try give(now, .send)
            } else if now.armed != nil {
                let next = try give(now, .confirm)
                // All of what it sends has to be on the screen first.
                now = next.ignored == "not_shown" && next.answered == before.answered ? try give(next, .scroll) : next
            } else {
                break
            }
        }
        XCTAssertEqual(now.answered, before.answered + 1, "one answer: \(now)")
        return now
    }

    /// Answers every card until the end screen, in three ways by turns: what is suggested, what
    /// refuses, and the first choice.
    private func night(_ qa: QAAx, picture wanted: Bool,
                       _ give: (QADeck, Press) throws -> QADeck) throws {
        var last = ""
        var count = 0
        while true {
            let deck = try front(qa, after: last)
            if deck.phase == "end" { break }
            count += 1
            XCTAssertLessThan(count, 60, "the night does not end: \(deck)")
            XCTAssertNotEqual(deck.phase, "void", "the built-in night changes no question on the screen: \(deck)")
            if wanted { picture(qa, String(format: "landscape-night-%02d-%@", count, deck.kind)) }
            last = deck.face
            _ = try finish(deck, try answer(qa, deck, turn: count, give), give)
        }
        let end = try wait(qa, "every answer is received", timeout: 30) {
            $0.phase == "end" && $0.held == 0 && $0.sending == 0
        }
        XCTAssertEqual(end.received, end.answered, "\(end)")
        XCTAssertEqual(end.problems, 0, "\(end)")
        print("DECK NIGHT answered=\(end.answered)")
    }

    private func answer(_ qa: QAAx, _ deck: QADeck, turn: Int,
                        _ give: (QADeck, Press) throws -> QADeck) throws -> QADeck {
        let by = name.contains("Keys") ? "key" : "touch"
        switch deck.asks {
        case "question":
            let options = deck.options
            let place = (deck.suggestedPlace ?? 0) + (turn % 2 == 0 ? 1 : 0)
            say(deck, choice: "answer", options: [[place % options]], by: by)
            return try give(deck, .choice(place % options))
        case "multi":
            // One more tick, or one less, than was suggested.
            let place = deck.options - 1
            let ticks = Set(deck.suggestedOptions.first ?? []).symmetricDifference([place])
            let picked = try give(deck, .choice(place))
            XCTAssertEqual(picked.answered, deck.answered, "a tick sends nothing: \(picked)")
            say(deck, choice: "answer", options: [ticks.sorted()], by: by)
            return try give(picked, .submit)
        case "questions":
            say(deck, choice: "answer", options: deck.suggestedOptions, by: by)
            return try give(deck, .submit)
        default:
            let refusal = deck.choices.firstIndex { ["stop", "decline", "plan-each"].contains($0.press) }
            let places = [deck.suggestedPlace, refusal, 0]
            let place = places[turn % 3] ?? 0
            say(deck, choice: deck.choices[place].press, options: nil, by: by)
            return try give(deck, .choice(place))
        }
    }
}

// MARK: - The pictures

extension DeckQA {
    /// A short night with every kind of card, and a picture of each, named for the driver.
    private func shots(_ orientation: String, _ device: UIDeviceOrientation, width: Int? = nil,
                       pulled: Bool = false) throws {
        let (app, qa) = try launch("shots-\(orientation)", night: "shots", device, width: width)
        if pulled { try pullIn(app, qa) }
        var taken = Set<String>()
        var last = ""
        var steps = 0
        func take(_ name: String) {
            if taken.insert(name).inserted { picture(qa, "\(orientation)-\(name)") }
        }
        while true {
            let deck = try front(qa, after: last)
            if deck.phase == "end" {
                if taken.contains("not-confirmed") { break }
                // The answer nobody takes comes back once its time is over.
                try wait(qa, "the answer that nobody took", timeout: 20) { $0.waiting > 0 }
                try pressed(qa, QADeckIDs.showNew, "it comes to the screen") { $0.phase != "end" }
                continue
            }
            if deck.notes > 0 {
                take("note")
                try pressed(qa, QADeckIDs.note, "the note was read") { $0.notes < deck.notes }
                last = ""
                continue
            }
            steps += 1
            XCTAssertLessThan(steps, 60, "the night does not end: \(deck)")
            last = deck.face
            if deck.card == Self.changing && !deck.back {
                // It changes while it is looked at; it must stay, and say so.
                try wait(qa, "the question on the screen changes", timeout: 15) { $0.phase == "void" }
                take("changed")
                // The answer that nobody took comes back to the same place, right behind the card on the
                // screen: when it comes later than the change it is the next card, and the changed
                // question the one after. That picture is missed when the question never comes.
                try pressed(qa, QADeckIDs.next, "the next card comes") { $0.phase != "void" }
                last = ""
                continue
            }
            take(deck.back ? "changed-again" : deck.kind)
            if deck.alerts > 0 && !taken.contains("alerts") {
                try pressed(qa, QADeckIDs.alerts, "all alerts are shown") { $0.aside == "Alerts" }
                take("alerts")
                try pressed(qa, QADeckIDs.alerts, "the question is shown again") { $0.aside == nil }
            }
            if !taken.contains("gaps") {
                try pressed(qa, QADeckIDs.gaps, "what the deck cannot see is shown") { $0.aside == "Gaps" }
                take("gaps")
                try pressed(qa, QADeckIDs.gaps, "the question is shown again") { $0.aside == nil }
            }
            if deck.kind == "long-diff" && !taken.contains("long-diff-scrolled") {
                let seen = try scroll(qa, deck)
                XCTAssertLessThan(seen.unseen, deck.unseen, "more of the diff was seen")
                take("long-diff-scrolled")
            }
            if deck.kind == "command", let place = deck.choices.firstIndex(where: { $0.press == "always" }) {
                if !taken.contains("armed") {
                    try pressed(qa, QADeckIDs.choices[place], "the lasting choice arms") { $0.armed != nil }
                    take("armed")
                    try wait(qa, "the first step is forgotten", timeout: 12) { $0.armed == nil }
                } else if !pulled && !taken.contains("reply") {
                    try reply(app, qa, deck, take)
                    continue
                }
            }
            try goOn(qa, deck, words: !pulled)
            // News is due. Whoever presses on is refused when it comes under the finger.
            if deck.card == Self.decided { try wait(qa, "the note of the terminal's decision", timeout: 15) { $0.notes > 0 } }
        }
        let end = try wait(qa, "every answer is sent", timeout: 30) { $0.phase == "end" && $0.held == 0 }
        XCTAssertEqual(end.waiting, 0, "\(end)")
        take("end")
        app.terminate()
        print("DECK SHOTS \(orientation) \(taken.sorted().joined(separator: " "))")
    }

    /// Makes the window narrow.
    private func pullIn(_ app: XCUIApplication, _ qa: QAAx) throws {
        let corner = app.coordinate(withNormalizedOffset: CGVector(dx: 0.998, dy: 0.998))
        corner.press(forDuration: 0.6, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.35, dy: 0.9)))
        try wait(qa, "the window is narrow", timeout: 15) { $0.text("class") == "narrow" }
        print("DECK WINDOW frame=\(app.frame)")
        try qa.touchReady(QADeckIDs.evidence, what: "the narrow window")
    }

    /// Answers with the owner's own words, typed into the field.
    private func reply(_ app: XCUIApplication, _ qa: QAAx, _ deck: QADeck, _ take: (String) -> Void) throws {
        try pressed(qa, QADeckIDs.reply, "the text field opens") { $0.phase == "typing" }
        try qa.settledKeyboard("the deck's field", timeout: 15)
        take("reply")
        app.typeText("Use the staging bucket, not production.")
        take("reply-text")
        say(deck, choice: "tell", options: nil, by: "touch")
        let typing = try XCTUnwrap(qa.read()?.deck)
        _ = try finish(deck, try answered(qa, QADeckIDs.sendText, typing)) { try self.touch(qa, $0, $1) }
    }

    /// Leaves the card as its suggestion says, or as a card without an answer is left.
    private func goOn(_ qa: QAAx, _ deck: QADeck, words: Bool) throws {
        switch deck.type {
        case "notice", "unreadable", "undelivered":
            try pressed(qa, QADeckIDs.dismiss, "\(deck.type) is dismissed") { $0.face != deck.face }
        default:
            var place = deck.suggestedPlace ?? 0
            if !words && deck.asks.isEmpty && deck.choices[place].press == "tell" {
                place = deck.choices.firstIndex { ["stop", "decline", "plan-each"].contains($0.press) } ?? 0
            }
            let set = ["multi", "questions"].contains(deck.asks)
            let options = deck.asks.isEmpty ? nil : deck.suggestedOptions
            say(deck, choice: set || !deck.asks.isEmpty ? "answer" : deck.choices[place].press, options: options, by: "touch")
            _ = try finish(deck, try touch(qa, deck, set ? .submit : .choice(place))) { try self.touch(qa, $0, $1) }
        }
    }

    /// One step with a finger.
    private func touch(_ qa: QAAx, _ deck: QADeck, _ press: Press) throws -> QADeck {
        switch press {
        case let .choice(place): return try tapChoice(qa, place, deck)
        case .submit: return try answered(qa, QADeckIDs.submit, deck)
        case .confirm: return try answered(qa, QADeckIDs.confirm, deck)
        case .send: return try answered(qa, QADeckIDs.sendText, deck)
        case .scroll: return try scroll(qa, deck)
        }
    }

    /// Two slow drags, so the list stands still when the picture is taken.
    private func scroll(_ qa: QAAx, _ deck: QADeck) throws -> QADeck {
        let evidence = try qa.find(QADeckIDs.evidence)
        for _ in 0..<2 {
            let from = evidence.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.7))
            let to = evidence.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2))
            from.press(forDuration: 0.1, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.3)
        }
        _ = qa.settledOrReason("after the scroll")
        return try ready(qa)
    }

    /// One press of a key, and what it did.
    private func key(_ app: XCUIApplication, _ qa: QAAx, _ key: String, _ deck: QADeck) throws -> QADeck {
        try ready(qa)
        app.typeKey(key, modifierFlags: [])
        if key == " " { return try wait(qa, "the deck after Space", timeout: 10) { $0.keys > deck.keys } }
        return try wait(qa, "key \(key) on \(deck.card)", timeout: 10) { $0.moved(from: deck) }
    }
}

// MARK: - Presses

extension DeckQA {
    private func launch(_ log: String, night: String?, _ orientation: UIDeviceOrientation,
                        width: Int? = nil) throws -> (XCUIApplication, QAAx) {
        let nights = ProcessInfo.processInfo.environment["DECK_NIGHTS"]
        let folder = try XCTUnwrap(nights, "DECK_NIGHTS is not set: run this through scripts/ios/deck-check.py")
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        var environment = [
            "YEBISU_QA_AX": "1",
            "YEBISU_SMOKE_OBSERVE": "1",
            "YEBISU_DECK_QA": "1",
            "YEBISU_DECK_QA_LOG": "deck-\(log).jsonl",
        ]
        if let night { environment["YEBISU_DECK_QA_FILE"] = "\(folder)/\(night).json" }
        if let width { environment["YEBISU_DECK_QA_WIDTH"] = String(width) }
        if !name.contains("Keys") { environment["YEBISU_QA_KEY_BAND_SOFTWARE_ONLY"] = "1" }
        XCUIDevice.shared.orientation = orientation
        app.launchEnvironment = environment
        start(app, log)
        let open = try wait(qa, "the deck is open with its cards", timeout: 60) {
            $0.open && $0.total > 0 && !$0.card.isEmpty && $0.phase != "checking"
        }
        print("DECK OPEN \(log) class=\(open.text("class") ?? "") total=\(open.total) frame=\(app.frame)")
        // The first touch after a launch can reach nothing: the evidence does nothing with one.
        try qa.touchReady(QADeckIDs.evidence, what: log)
        return (app, qa)
    }

    /// app.launch(), once more when all that went wrong is that XCTest gave up waiting for it (class L,
    /// docs/ci-simulator.md). The second launch writes lines of its own, so the driver sees that nothing
    /// was pressed in the first. Any other issue, and one of the second launch, fails the test.
    private func start(_ app: XCUIApplication, _ log: String) {
        for again in [false, true] {
            launchIssues = []
            continueAfterFailure = true
            app.launch()
            continueAfterFailure = false
            let issues = launchIssues ?? []
            launchIssues = nil
            let texts = issues.map(\.compactDescription)
            if issues.isEmpty { return }
            guard !again, texts.allSatisfy({ $0.contains("Timed out attempting to launch app") }) else {
                for issue in issues { record(issue) }
                return
            }
            QAAx.resend(kind: "launch-retry", id: log, reason: texts.joined(separator: "; "))
            app.terminate()
            app.launchEnvironment["YEBISU_DECK_QA_LOG"] = "deck-\(log)-again.jsonl"
        }
    }

    /// Where the keyboard covers `id`, the app is at fault: that fails the test by name, and the
    /// keyboard is hidden, as the owner would have to, so that the rest is still looked at.
    private func uncover(_ qa: QAAx, _ id: String) throws {
        let keyboard = qa.app.keyboards.firstMatch
        guard keyboard.exists else { return }
        let keys = keyboard.frame
        let button = try qa.find(id).frame
        guard keys.contains(CGPoint(x: button.midX, y: button.midY)) else { return }
        save("keyboard-covers")
        continueAfterFailure = true
        XCTFail("the keyboard \(keys) covers \(id) \(button) in the window \(qa.app.frame); "
                + "the app keeps \(qa.read()?.keyboard ?? 0) pt free for it")
        continueAfterFailure = false
        qa.app.keyboards.buttons["Hide keyboard"].firstMatch.tap()
        usleep(1_500_000)
    }

    /// The card on the screen once it is another one than `last` (its `face`) and takes presses.
    private func front(_ qa: QAAx, after last: String = "") throws -> QADeck {
        try wait(qa, "a card after \(last.isEmpty ? "none" : last)", timeout: 20) {
            $0.ready && ($0.phase == "end" || ($0.face != last && $0.phase != "checking"))
        }
    }

    /// What is on the screen has been there, unchanged, for long enough to take a press, and the last
    /// answer is a second old.
    @discardableResult
    private func ready(_ qa: QAAx) throws -> QADeck {
        try wait(qa, "the screen takes presses", timeout: 10) { $0.takesPresses }
    }

    /// The pressed button of the choice at `place`; its page is turned to when it is not drawn.
    @discardableResult
    private func tapChoice(_ qa: QAAx, _ place: Int, _ deck: QADeck) throws -> QADeck {
        let id = QADeckIDs.choices[place]
        for _ in 0..<4 where !qa.element(id).exists {
            let page = qa.read()?.deck?.page ?? 0
            try pressed(qa, QADeckIDs.more, "the next page of the choices") { $0.page != page }
        }
        return try answered(qa, id, deck)
    }

    /// Presses `id`, which answers the card, arms it or ticks an option.
    @discardableResult
    private func answered(_ qa: QAAx, _ id: String, _ deck: QADeck) throws -> QADeck {
        if id == QADeckIDs.sendText { try uncover(qa, id) }
        return try pressed(qa, id, "\(id) on \(deck.card)") { $0.moved(from: deck) || $0.ignored == "not_shown" }
    }

    /// A finger down on `id` for 1.5 s while the card is replaced: nothing is answered, not even
    /// after the two seconds an answer is held.
    private func hold(_ qa: QAAx, _ id: String, _ what: String, _ deck: QADeck) throws {
        try ready(qa)
        let button = try qa.find(id)
        button.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).press(forDuration: 1.5)
        let void = try wait(qa, "\(what): void", timeout: 10) { $0.phase == "void" }
        XCTAssertEqual(void.card, deck.card, "the card stays on the screen: \(void)")
        sleep(3)
        let after = try wait(qa, "\(what): still void", timeout: 5) { $0.phase == "void" }
        XCTAssertEqual([after.answered, after.held, after.sending], [deck.answered, 0, 0], "\(what): \(after)")
    }

    /// Presses `id` with a finger, once the screen takes presses, and waits until `until` holds. Sent
    /// once more only when the app's receipts prove that no touch arrived; a press that the deck
    /// refused fails.
    @discardableResult
    private func pressed(_ qa: QAAx, _ id: String, _ what: String, for time: TimeInterval? = nil,
                         _ until: @escaping (QADeck) -> Bool) throws -> QADeck {
        let element = try qa.find(id)
        let before = try qa.waitState("\(id) takes presses", timeout: 10) { $0.deck?.takesPresses == true }
        for attempt in 1...2 {
            let centre = element.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
            if let time { centre.press(forDuration: time) } else { centre.tap() }
            do {
                return try wait(qa, what, timeout: 6, until)
            } catch QAAxError.timeout {
                let (after, reason) = qa.settledOrReason("after the press on \(id)")
                let verdict = PressVerdict.of(before: before, after: after, id: id)
                let lost: Bool
                switch verdict {
                case .lostProven, .cancelled: lost = attempt == 1
                default: lost = false
                }
                guard lost else {
                    save("press-failed")
                    let refused = "ignored: \(after?.deck?.ignored ?? "nothing")"
                    throw QAAxError.pressNotDelivered(id: id, attempts: attempt,
                                                      reason: "\(what): \(verdict), \(refused) \(reason)",
                                                      before: before.text, after: after?.text ?? "nil")
                }
                QAAx.resend(kind: "press-retry", id: id, reason: "\(what): \(verdict)")
            }
        }
        throw QAAxError.timeout(what: what, seconds: 0, reads: 0, last: qa.read()?.text ?? "nil")
    }

    @discardableResult
    private func wait(_ qa: QAAx, _ what: String, timeout: TimeInterval, _ until: @escaping (QADeck) -> Bool) throws -> QADeck {
        let state = try qa.waitState(what, timeout: timeout) { $0.deck.map(until) ?? false }
        return try XCTUnwrap(state.deck)
    }

    /// What the next press means to answer, for the driver to compare with what arrived.
    private func say(_ deck: QADeck, choice: String, options: [[Int]]?, by: String) {
        var record: [String: Any] = ["card": deck.card, "version": deck.version, "type": deck.type,
                                     "choice": choice, "by": by, "test": name]
        if let options { record["options"] = options }
        let data = (try? JSONSerialization.data(withJSONObject: record, options: [.sortedKeys])) ?? Data()
        print("DECK PRESS " + (String(data: data, encoding: .utf8) ?? "{}"))
    }

    private func picture(_ qa: QAAx, _ name: String) {
        _ = qa.settledOrReason("before the picture \(name)")
        save(name)
    }

    private func save(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}

// MARK: - qa.state.deck

/// `qa.state`'s `deck` (crates/yebisu/src/shell/deck/qa.rs).
struct QADeck: CustomStringConvertible {
    let raw: [String: Any]

    var description: String { "\(raw)" }
    func text(_ key: String) -> String? { raw[key] as? String }
    func count(_ key: String) -> Int { raw[key] as? Int ?? 0 }

    var open: Bool { raw["open"] as? Bool ?? false }
    /// The screen has not changed for 400 ms, so a press counts.
    var ready: Bool { raw["ready"] as? Bool ?? false }
    /// A number, or a tap for an answer, is not dropped as one that was meant for the card before.
    var takesPresses: Bool { ready && (raw["press_counts"] as? Bool ?? false) }
    /// The same of Return.
    var returnCounts: Bool { raw["return_counts"] as? Bool ?? false }
    /// The first eight characters of the question's id; empty on the end screen and on a card
    /// without a question.
    var card: String { text("card") ?? "" }
    var version: Int { count("version") }
    var phase: String { text("phase") ?? "" }
    var type: String { text("type") ?? "" }
    var armed: String? { text("armed") }
    var ignored: String? { text("ignored") }
    var back: Bool { raw["back"] as? Bool ?? false }
    var total: Int { count("total") }
    var waiting: Int { count("waiting") }
    var answered: Int { count("answered") }
    var received: Int { count("received") }
    var problems: Int { count("problems") }
    var held: Int { count("held") }
    var sending: Int { count("sending") }
    var unseen: Int { count("unseen_rows") }
    var page: Int { count("page") }
    /// Answers without effect that were not read yet, and what stands beside the choices.
    var notes: Int { count("notes") }
    /// Keys the deck was told of since the launch.
    var keys: Int { count("keys") }
    var alerts: Int { count("alerts") }
    /// What stands in the place of the evidence.
    var aside: String? { text("aside") }

    /// The options picked so far, for each question.
    var ticks: [[Int]] { raw["ticks"] as? [[Int]] ?? [] }

    /// Which card it is, with its words: another version is another face.
    var face: String { "\(card)/\(type)/\(version)" }

    /// A press had an effect on `before`: it answered, armed, sent the second step, ticked, or
    /// opened or left the field.
    func moved(from before: QADeck) -> Bool {
        answered > before.answered || armed != before.armed || ticks != before.ticks
            || (phase == "typing") != (before.phase == "typing")
    }

    /// The numbered buttons: the digit that presses each, and what it stands for.
    var choices: [(number: Int, press: String)] {
        let pairs = raw["choices"] as? [[Any]] ?? []
        return pairs.compactMap { pair in
            guard pair.count == 2, let number = pair[0] as? Int, let press = pair[1] as? String else { return nil }
            return (number, press)
        }
    }

    /// How many of the buttons are options of the question on the screen; the rest answer the form
    /// otherwise.
    var options: Int { choices.filter { $0.press.first?.isNumber == true }.count }

    /// `question`, `questions` or `multi`, or empty for a card that asks for a choice.
    var asks: String { ["question", "questions", "multi"].contains(type) ? type : "" }

    private var suggested: [String: Any] { raw["suggested"] as? [String: Any] ?? [:] }
    var suggestedOptions: [[Int]] { suggested["options"] as? [[Int]] ?? [] }
    /// The place of the suggested button; nil without a suggestion this card can take.
    var suggestedPlace: Int? {
        guard let choice = suggested["choice"] as? String else { return nil }
        if type == "question" { return suggestedOptions.first?.first }
        return choices.firstIndex { $0.press == choice }
    }

    /// The name of the card's picture.
    var kind: String {
        switch type {
        case "diff": return count("changed_lines") > 24 ? "long-diff" : "short-diff"
        case "undelivered": return "not-confirmed"
        default: return type
        }
    }
}

extension QAState {
    var deck: QADeck? {
        (raw["deck"] as? [String: Any]).map { QADeck(raw: $0) }
    }
}

/// The deck's identifiers (crates/yebisu/src/qa_ax_ids.rs; qa-ax-ids-check.py ties them).
private enum QADeckIDs {
    static let evidence = "qa.deck.evidence"
    static let choices = [
        "qa.deck.choice.1", "qa.deck.choice.2", "qa.deck.choice.3",
        "qa.deck.choice.4", "qa.deck.choice.5", "qa.deck.choice.6",
    ]
    static let confirm = "qa.deck.confirm"
    static let submit = "qa.deck.submit"
    static let reply = "qa.deck.reply"
    static let sendText = "qa.deck.send-text"
    static let next = "qa.deck.next"
    static let more = "qa.deck.more"
    static let showNew = "qa.deck.show-new"
    static let dismiss = "qa.deck.dismiss"
    static let note = "qa.deck.note"
    static let alerts = "qa.deck.alerts"
    static let gaps = "qa.deck.gaps"
}
