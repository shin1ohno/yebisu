import XCTest

// The guided device session (docs/device-session.md) under the real UIKit: start page, every gesture of the
// shipped catalog in its order, summary. The hand does what the card says as far as XCUITest can, and says
// "cannot do this now" where it cannot, so the session goes on either way. This test does not judge: it prints
// one DEVICE_SESSION_STEP line with a picture per step, and scripts/ios/session-check.py judges them together
// with the session's own record. Nothing here proves a real keyboard, input method or finger.
extension SmokeQA {
    /// The prompt of pane p1 of the practice host.
    private static let prompt = "h1/p1 $"

    func testDeviceSession() throws {
        continueAfterFailure = true
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let hand = DeviceSessionHand(app, test: self)
        defer { hand.keepSteps() }
        app.terminate()
        XCUIDevice.shared.orientation = .portrait
        // Past this time the rest of the session is only walked through, so that the driver still gets its end.
        let limit = ProcessInfo.processInfo.environment["DEVICE_SESSION_SECONDS"].flatMap(TimeInterval.init) ?? 900
        let began = Date()
        try hand.launch()
        hand.note("start")
        try hand.press(DeviceSessionIds.begin, what: "the first setup page") { $0?.page == "setup" }

        var japanese = false
        var relaunched = false
        // A process whose animations XCTest miscounted costs 3 s with every key (QAIdleGuard), most often after
        // the stages that change hosts without a hand. Each such process is replaced once.
        var caught = QAIdleGuard.caught
        // More rounds than a session has cards: a session that stands still must end here.
        for _ in 0..<200 {
            let card = try hand.next()
            if card.page == "summary" { break }
            if QAIdleGuard.caught > caught, ["keys", "ime"].contains(card.stage), card.turn != "broken" {
                caught = QAIdleGuard.caught
                try hand.relaunch(card.gesture, as: "fresh-\(caught)")
                continue
            }
            if card.page == "setup" {
                hand.note("\(card.stage)-setup")
                guard ["start", "keys", "ime"].contains(card.stage) else {
                    try hand.skipStage(card)
                    continue
                }
                if card.stage == "ime" {
                    japanese = hand.switchToJapanese()
                    hand.note("japanese", ["composes": japanese])
                }
                // A gesture of the app alone can be over before anybody reads the card.
                try hand.press(DeviceSessionIds.ready, what: "\(card.gesture) began") {
                    $0.map { $0.page != "setup" || $0.gesture != card.gesture } ?? false
                }
                continue
            }
            let gesture = card.gesture
            hand.note("\(gesture)-begin")
            try hand.readyToType()
            var seen = false
            do {
                if card.turn == "broken" || Date().timeIntervalSince(began) > limit {
                    print("DEVICE_SESSION \(gesture) is not played: turn \(card.turn), \(Int(Date().timeIntervalSince(began))) s")
                } else if gesture == "keys.ctrl_held" && !relaunched {
                    relaunched = true
                    hand.strike("g", .control, as: "ctrl-g")
                    try hand.relaunch(gesture)
                    continue
                } else {
                    seen = try play(gesture, hand, japanese: japanese)
                    // A composition that the software keyboard's Return confirmed stays in the input method, which
                    // gives it to the next gesture (run 53225959771). Another input source and back empties it.
                    if card.stage == "ime", japanese { japanese = hand.switchToJapanese() }
                }
            } catch {
                hand.note("\(gesture)-error", ["error": "\(error)"])
                XCTFail("\(gesture): \(error)")
            }
            try hand.leave(gesture, seen: seen)
        }
        let end = hand.note("summary")
        guard end?.page == "summary" else { return XCTFail("the session did not come to its summary") }
        try hand.press(DeviceSessionIds.close, what: "the card is gone") { $0 == nil }
        hand.note("closed")
        XCTAssertEqual(app.state, .runningForeground)
    }

    /// Does what the card of `gesture` says; true when the hand did all of it and answered every question.
    private func play(_ gesture: String, _ hand: DeviceSessionHand, japanese: Bool) throws -> Bool {
        switch gesture {
        case "start.build": return true
        case "keys.printf": return try printf(hand)
        case "keys.text": return try text(hand)
        case "keys.emoji":
            // Nobody here can open the emoji picker, so the time goes to the iPad: turn it, leave and come back.
            hand.note("rotation-before")
            try rotate(hand.qa, to: .landscapeLeft, landscape: true)
            hand.note("rotation-landscape")
            try rotate(hand.qa, to: .portrait, landscape: false)
            hand.note("rotation-after")
            try hand.visitHome(gesture)
            return false
        case "keys.arrow_held":
            // A short press: XCUITest cannot hold a key. The claims stay open, because yebisu did nothing wrong.
            hand.strike(.upArrow, as: "up")
            hand.note("keys.arrow_held-typed")
            return false
        case "keys.ctrl_held":
            hand.strike("g", .control, as: "ctrl-g")
            hand.strike("j", as: "j")
            hand.note("keys.ctrl_held-typed")
            return false
        case "keys.cat": return try cat(hand)
        case "keys.escape": return try escape(hand)
        default:
            guard japanese else { return false }
            return try sentence(gesture, hand)
        }
    }

    // MARK: The stage "keys". The answers come from the rows that were drawn beside the card, as in the scripted
    // hand of the host tests (device_check/hand_tests/keys.rs).

    private func printf(_ hand: DeviceSessionHand) throws -> Bool {
        try hand.tapTerminal()
        hand.type("printf ")
        try hand.handleCard("keys.printf")
        hand.type("'M1-once\\n'z")
        hand.typeSpecial(.delete, as: "backspace")
        hand.typeSpecial(.return, as: "enter")
        let card = hand.look("the prompt after the command") { $0.rows.count >= 3 && $0.rows.last == Self.prompt }
        hand.note("keys.printf-typed")
        let rows = card?.rows ?? []
        let commands = rows.filter { $0.contains("printf") }
        let outputs = rows.filter { $0 == "M1-once" }.count
        let choice: String
        if commands.isEmpty { choice = "unseen" }
        else if commands.contains(where: { $0.hasSuffix("z") }) { choice = "z_left" }
        else if outputs == 0 { choice = "no_output" }
        else if commands.count > 1 { choice = "command_twice" }
        else { choice = outputs > 1 ? "output_twice" : "one_each" }
        try hand.answer("keys.printf", "lines", choice)
        return true
    }

    private func text(_ hand: DeviceSessionHand) throws -> Bool {
        let text = "fresh-156; Kilo (maru), ok?"
        hand.type(text)
        let whole = "\(Self.prompt) \(text)"
        let card = hand.look("the typed text") { $0.rows.last == whole }
        hand.note("keys.text-typed")
        let shown = card?.rows.last ?? ""
        func count(_ text: String, _ letter: Character) -> Int { text.filter { $0 == letter }.count }
        let missing = whole.contains { count(shown, $0) < count(whole, $0) }
        let doubled = shown.contains { count(shown, $0) > count(whole, $0) }
        let choice: String
        switch (shown.isEmpty, missing, doubled) {
        case (true, _, _): choice = "unseen"
        case (_, false, false): choice = "each_once"
        case (_, true, false): choice = "missing"
        case (_, false, true): choice = "doubled"
        case (_, true, true): choice = "both"
        }
        try hand.answer("keys.text", "typed", choice)
        return true
    }

    private func cat(_ hand: DeviceSessionHand) throws -> Bool {
        hand.type("nekox")
        hand.typeSpecial(.delete, as: "backspace")
        hand.typeSpecial(.return, as: "enter")
        for (key, name) in [(XCUIKeyboardKey.leftArrow, "left"), (.rightArrow, "right"), (.upArrow, "up"), (.downArrow, "down")] {
            hand.strike(key, as: name)
        }
        hand.strike("c", .control, as: "ctrl-c")
        let card = hand.look("the prompt after cat") { $0.rows.last == Self.prompt }
        hand.note("keys.cat-typed")
        let rows = card?.rows ?? []
        let lines = rows.filter { $0 == "neko" }.count
        try hand.answer("keys.cat", "neko", rows.isEmpty ? "unseen" : ["none", "one", "two"][safe: lines] ?? "more")
        // `cat` itself stands behind the first prompt.
        let prompts = rows.filter { $0 == Self.prompt }.count
        try hand.answer("keys.cat", "after", rows.isEmpty ? "unseen" : ["cat", "prompt"][safe: prompts] ?? "prompts")
        return true
    }

    private func escape(_ hand: DeviceSessionHand) throws -> Bool {
        hand.type("ik")
        hand.typeSpecial(.escape, as: "escape")
        func shows(_ card: SessionCard?, _ mode: String) -> Bool { card?.rows.contains { $0.contains(mode) } ?? false }
        let card = hand.look("the editor's mode") { shows($0, "NORMAL") }
        hand.note("keys.escape-typed")
        let mode = shows(card, "INSERT") ? "insert" : shows(card, "NORMAL") ? "normal" : "neither"
        try hand.answer("keys.escape", "mode", mode)
        return true
    }

    // MARK: The stage "ime", with the Simulator's own Japanese input method. Nobody here sees the candidate
    // window, so its questions stay open and the card hears in the end that the gesture cannot be done.

    private func sentence(_ gesture: String, _ hand: DeviceSessionHand) throws -> Bool {
        switch gesture {
        case "ime.sentence":
            try hand.compose(gesture, "kyouhanihongowonyuuryokusuru", clause: 1)
            candidates(gesture, hand)
            hand.confirm(gesture)
        case "ime.rotate":
            try hand.compose(gesture, "asitahatoukyouhesyuttyousuru", clause: 1)
            candidates(gesture, hand)
            try rotate(hand.qa, to: .landscapeLeft, landscape: true)
            hand.note("\(gesture)-landscape")
            try rotate(hand.qa, to: .portrait, landscape: false)
            hand.note("\(gesture)-portrait")
            hand.confirm(gesture)
        case "ime.escape":
            hand.type("kesitekudasai")
            try hand.qa.waitState("\(gesture): the reading is composed", timeout: 8) { !hand.marked($0).isEmpty }
            hand.note("\(gesture)-typed")
            hand.typeSpecial(.escape, as: "escape")
            _ = try? hand.qa.waitState("\(gesture): the first Esc", timeout: 3) { hand.marked($0).isEmpty }
            hand.note("\(gesture)-first")
            hand.typeSpecial(.escape, as: "escape")
            hand.note("\(gesture)-second")
        case "ime.pane_switch":
            try hand.compose(gesture, "furuikiroku")
            // The practice host switches by itself 7 s after the first marked text.
            _ = hand.look("the other pane", timeout: 20) { $0.rows.contains { $0.hasPrefix("h1/p2 $") } }
            hand.note("\(gesture)-switched")
            hand.confirm(gesture)
            try hand.tapTerminal()
            try hand.compose(gesture, "atarasiibunsyou")
            hand.confirm(gesture)
        case "ime.right_edge":
            try hand.compose(gesture, "migihasimadenagaibunwohenkansitemiru", clause: 1)
            candidates(gesture, hand)
            hand.confirm(gesture)
        default:
            // ime.emoji_clause needs an eye on the candidates, and a gesture that came later its own play.
            return false
        }
        return false
    }

    /// Asks for the candidates of the clause and gives UIKit's window a moment for the picture.
    private func candidates(_ gesture: String, _ hand: DeviceSessionHand) {
        hand.strike(" ", as: "space")
        _ = try? hand.qa.settled("\(gesture): the candidates")
        hand.note("\(gesture)-candidates")
    }
}

private extension Array {
    subscript(safe index: Int) -> Element? { indices.contains(index) ? self[index] : nil }
}
