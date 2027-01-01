import XCTest

// Option B (owner decision 2026-12-01): with no trackpad or keyboard, a finger opens a web address by
// touching and holding it, lifting, and tapping Open in Browser on the card that names the exact
// destination. YEBISU_URL_TAP_QA shows the L66 link fixture (terminal_links/qa.rs) and publishes each
// link's window point in qa.state `url_targets`; the card publishes `url_card` (token, phase, event,
// host, sha256, opened/stale receipts) and `url_card_bounds`. An open is judged by Safari coming to the
// front and the app's own receipt of the exact request it handed UIKit (`url_open_last`), never by the
// card's own state. "No byte for the terminal" is judged after the run by url-touch-check.py from the
// private peer's log: every action here is bracketed by typed FIFO markers `qs<n>q` ... `qe<n>q`, and
// only the scroll cases (n >= 50) may carry wheel input between them. Simulator touches do not prove
// a physical finger, IME or Stage Manager (AGENTS.md); those stay the owner's iPad check.
extension SmokeQA {
    private static let touchSafari = "com.apple.mobilesafari"

    private func touchTarget(_ state: QAState, _ name: String) -> CGVector? {
        guard let targets = state.raw["url_targets"] as? [String: Any],
              let point = targets[name] as? [Double], point.count == 2 else { return nil }
        return CGVector(dx: point[0], dy: point[1])
    }

    private func touchPoint(_ app: XCUIApplication, _ at: CGVector) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(at)
    }

    private func card(_ state: QAState) -> [String: Any] { state.raw["url_card"] as? [String: Any] ?? [:] }
    private func cardEvent(_ state: QAState) -> String { card(state)["event"] as? String ?? "" }
    private func cardPhase(_ state: QAState) -> String { card(state)["phase"] as? String ?? "" }
    private func cardOpened(_ state: QAState) -> Int { card(state)["opened"] as? Int ?? 0 }

    private func touchOpenedURL(_ state: QAState) -> String? {
        (state.raw["url_open_last"] as? [String: Any])?["url"] as? String
    }

    /// Link `name`'s point once it held still for two seconds in the same frame.
    private func touchFixture(_ qa: QAAx, _ name: String) throws -> (QAState, CGVector) {
        var last: (CGVector, String)?
        let start = Date()
        while true {
            let state = try qa.waitState("url_targets has \(name)", timeout: 30) { touchTarget($0, name) != nil }
            let point = try XCTUnwrap(touchTarget(state, name))
            let frame = "\((state.raw["url_targets"] as? [String: Any])?["surface"] ?? "nil")"
            if let last, last.0 == point, last.1 == frame { return (state, point) }
            if Date().timeIntervalSince(start) > 45 {
                XCTFail("\(name): its point and frame never held for two seconds (last \(point) \(frame))")
                return (state, point)
            }
            last = (point, frame)
            sleep(2)
        }
    }

    /// `scroll`: the peer's frames list one pane (YEBISU_SCROLL_QA, as SmokeQA+Scroll.swift), so an
    /// outside pan reaches it as wheel input the FIFO check can see.
    private func launchTouchFixture(_ app: XCUIApplication, _ qa: QAAx, core: Bool, scroll: Bool = false) throws {
        app.terminate()
        var environment = [
            "YEBISU_SMOKE_OBSERVE": "1",
            "YEBISU_QA_AX": "1",
            "YEBISU_URL_TAP_QA": "1",
        ]
        environment[core ? "YEBISU_CORE_QA" : "YEBISU_TERMINAL_QA"] = "1"
        if scroll { environment["YEBISU_SCROLL_QA"] = "1" }
        app.launchEnvironment = environment
        XCUIDevice.shared.orientation = .landscapeLeft
        app.launch()
        if core {
            _ = try qa.waitState("the Herdr 2 terminal is connected", timeout: 60) {
                $0.bool("connected") == true && $0.corePanes == 1
            }
        }
    }

    /// Types FIFO marker `text` on the hardware keyboard, one key each, after any card closed.
    private func marker(_ app: XCUIApplication, _ text: String) {
        usleep(400_000)
        for key in text { app.typeKey(String(key), modifierFlags: []) }
        usleep(600_000)
    }

    /// Holds link `name` for 1.2 s and lifts; returns the state once the card left Holding (and,
    /// for a Herdr 1 edge address, Resolving).
    @discardableResult
    private func holdLink(_ app: XCUIApplication, _ qa: QAAx, _ name: String) throws -> QAState {
        let (before, at) = try touchFixture(qa, name)
        print("URLTOUCH \(name): hold at \(at), card \(card(before))")
        touchPoint(app, at).press(forDuration: 1.2)
        let shown = try qa.waitState("\(name): a released card", timeout: 20) {
            $0.count("url_card_shown") > before.count("url_card_shown")
                && ["Ready", "Refused"].contains(cardPhase($0))
        }
        XCTAssertEqual(shown.count("url_open"), before.count("url_open"), "\(name): opened by the hold")
        print("URLTOUCH \(name): card \(card(shown)) bounds \(shown.raw["url_card_bounds"] ?? "nil")")
        return shown
    }

    /// Taps a card button by its QA identifier without waiting on qa.state (Open may hand the
    /// screen to Safari before the press count is published).
    private func tapCard(_ qa: QAAx, _ id: String) throws {
        let element = try qa.find(id, timeout: 10)
        try qa.coordinate(element, id: id, at: CGVector(dx: 0.5, dy: 0.5)).tap()
    }

    /// Holds `name`, taps Open; Safari must come to the front and the app's receipt must name the
    /// exact address `want` accepts, once.
    private func touchOpens(_ app: XCUIApplication, _ qa: QAAx, _ name: String, _ n: Int,
                            want: (String) -> Bool) throws {
        marker(app, "qs\(n)q")
        let before = try XCTUnwrap(qa.read())
        let ready = try holdLink(app, qa, name)
        XCTAssertEqual(cardPhase(ready), "Ready", "\(name): not confirmable")
        try tapCard(qa, QAIds.urlCardOpen)
        let safari = XCUIApplication(bundleIdentifier: Self.touchSafari)
        XCTAssertTrue(safari.wait(for: .runningForeground, timeout: 30), "\(name): Safari did not come to the front")
        save("url-touch-\(name)-safari")
        app.activate()
        try requireState(app, [.runningForeground], "back to yebisu after \(name)")
        let after = try qa.waitState("\(name): one open request", timeout: 30) {
            $0.count("url_open") == before.count("url_open") + 1
        }
        let url = try XCTUnwrap(touchOpenedURL(after), "\(name): no url_open_last")
        print("URLTOUCH \(name): opened \(url) card \(card(after))")
        XCTAssertTrue(want(url), "\(name): opened \(url)")
        XCTAssertEqual(cardOpened(after), cardOpened(before) + 1, "\(name): card receipt")
        sleep(2)
        XCTAssertEqual(try XCTUnwrap(qa.read()).count("url_open"), after.count("url_open"), "\(name): opened twice")
        marker(app, "qe\(n)q")
    }

    /// Holds `name`, whose card must be refused: Open opens nothing, yebisu stays in front.
    private func touchRefuses(_ app: XCUIApplication, _ qa: QAAx, _ name: String, _ n: Int, _ reason: String,
                              open: String? = QAIds.urlCardOpen) throws {
        marker(app, "qs\(n)q")
        let shown = try holdLink(app, qa, name)
        XCTAssertEqual(cardPhase(shown), "Refused", "\(name)")
        let said = card(shown)["refused"] as? String ?? ""
        XCTAssertTrue(said.hasPrefix(reason), "\(name): '\(said)'")
        save("url-touch-\(name)-refused")
        if let open { try tapCard(qa, open) }
        sleep(2)
        let after = try XCTUnwrap(qa.read())
        XCTAssertEqual(after.count("url_open"), shown.count("url_open"), "\(name): a refused card opened")
        XCTAssertEqual(app.state, .runningForeground)
        try qa.press(QAIds.urlCardCancel, what: "\(name): cancelled") { self.cardEvent($0) == "cancelled" }
        marker(app, "qe\(n)q")
    }

    /// The software keyboard up over a terminal tap, so marker keys reach the terminal.
    private func touchKeyboard(_ qa: QAAx) throws {
        try qa.press(QAIds.terminalInput, effect: 10, what: "the software keyboard is up") { $0.keyboardUp }
        _ = try qa.settledKeyboard("url touch keyboard up")
    }

    func testUrlTouchHerdr1() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchTouchFixture(app, qa, core: false)
        _ = try touchFixture(qa, "plain")
        try touchKeyboard(qa)
        // Positive control: an allowed text between markers reaches the peer.
        marker(app, "qs0q")
        marker(app, "ok")
        marker(app, "qe0q")
        save("url-touch-herdr1-fixture")
        try touchOpens(app, qa, "plain", 1) { $0 == "https://example.com/l66?q=plain" }
        try touchOpens(app, qa, "osc8", 2) { $0 == "https://example.com/l66/osc8" }
        try touchOpens(app, qa, "wrapped", 3) { $0 == "https://example.com/l66/wrapped/0123456789abcdef" }
        try touchRefuses(app, qa, "mailto", 4, "Not opened: mailto: link")
        // Its button is Show File, which reads the file (parity #958).
        try touchRefuses(app, qa, "path", 5, "Not opened: a file path", open: nil)
    }

    func testUrlTouchHerdr2() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchTouchFixture(app, qa, core: true)
        _ = try touchFixture(qa, "core_plain")
        save("url-touch-herdr2-fixture")
        try touchOpens(app, qa, "core_plain", 11) { $0 == "https://example.com/l66/core-plain" }
        try touchOpens(app, qa, "core_osc8", 12) { $0 == "https://example.com/l66/core-osc8" }
        let prefix = "https://example.com/l66/core-wrapped/"
        try touchOpens(app, qa, "core_wrapped", 13) { url in
            url.hasPrefix(prefix + "x") && url.dropFirst(prefix.count).allSatisfy { $0 == "x" }
        }
    }

    func testUrlTouchCancelAndScroll() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchTouchFixture(app, qa, core: false, scroll: true)
        _ = try touchFixture(qa, "plain")
        try touchKeyboard(qa)
        // Cancel: the card goes, nothing opens, no input.
        marker(app, "qs21q")
        let shown = try holdLink(app, qa, "plain")
        try qa.press(QAIds.urlCardCancel, what: "cancelled") { self.cardEvent($0) == "cancelled" }
        XCTAssertEqual(try XCTUnwrap(qa.read()).count("url_open"), shown.count("url_open"))
        marker(app, "qe21q")
        // An outside tap only closes the card: counted, and no input between the markers.
        marker(app, "qs22q")
        let again = try holdLink(app, qa, "plain")
        let terminal = qa.element(QAIds.terminalInput)
        terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.05)).tap()
        let outside = try qa.waitState("outside tap closed the card", timeout: 10) {
            $0.count("url_card_outside") == again.count("url_card_outside") + 1
        }
        XCTAssertEqual(outside.count("url_open"), again.count("url_open"))
        marker(app, "qe22q")
        // An outside pan closes the card and scrolls: wheel input only, between markers 51.
        marker(app, "qs51q")
        let third = try holdLink(app, qa, "plain")
        let top = terminal.coordinate(withNormalizedOffset: CGVector(dx: 0.85, dy: 0.1))
        top.press(forDuration: 0.05, thenDragTo: top.withOffset(CGVector(dx: 0, dy: 200)),
                  withVelocity: XCUIGestureVelocity(200), thenHoldForDuration: 0.5)
        let scrolled = try qa.waitState("outside scroll closed the card", timeout: 10) {
            $0.count("url_card_scroll_dismiss") == third.count("url_card_scroll_dismiss") + 1
        }
        XCTAssertEqual(scrolled.count("url_open"), third.count("url_open"))
        sleep(2)
        marker(app, "qe51q")
        save("url-touch-after-scroll")
    }

    func testUrlTouchSelectionAndNativeMenu() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchTouchFixture(app, qa, core: false)
        _ = try touchFixture(qa, "plain")
        try touchKeyboard(qa)
        // Copy/Paste… closes the card and asks UIKit for the native edit menu at the press.
        marker(app, "qs31q")
        let shown = try holdLink(app, qa, "plain")
        try qa.press(QAIds.urlCardCopyPaste, what: "the native menu was asked for") {
            $0.count("menu_presented") == shown.count("menu_presented") + 1
        }
        let menu = app.menuItems.firstMatch
        let visible = menu.waitForExistence(timeout: 5)
        print("URLTOUCH native menu visible \(visible): \(app.menuItems.allElementsBoundByIndex.map(\.label))")
        save("url-touch-copy-paste-menu")
        XCTAssertTrue(visible, "Copy/Paste…: no UIKit edit menu item")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.95)).tap()
        marker(app, "qe31q")
        // Select mode + Option A (T5): a hold over a link claims a one-cell range and keeps
        // the Edit Bar instead of opening either a link card or UIKit's long-press menu.
        try qa.press(QAIds.tabsMore, what: "the overflow menu") { $0.string("menu") != nil }
        try qa.press(QAIds.menuSelectText, what: "Select mode") { $0.bool("selecting") == true }
        let before = try XCTUnwrap(qa.read())
        let (_, at) = try touchFixture(qa, "plain")
        touchPoint(app, at).press(forDuration: 1.2)
        let after = try qa.waitState("Select mode hold selected one cell", timeout: 10) { state in
            guard state.count("touch_selection_claimed") > before.count("touch_selection_claimed"),
                  let sel = state.raw["touch_selection"] as? [String: Any],
                  let anchor = sel["anchor"] as? [Int],
                  let end = sel["end"] as? [Int] else { return false }
            return anchor == end && sel["dragging"] as? Bool == false && sel["owned"] as? Bool == false
        }
        let selectMenu = app.menuItems.firstMatch.waitForExistence(timeout: 2)
        save("url-touch-select-mode")
        print("URLTOUCH select mode: menu \(selectMenu) sel \(after.raw["touch_selection"] ?? "nil") card \(card(after))")
        XCTAssertEqual(after.count("url_card_shown"), before.count("url_card_shown"), "a card over Select mode")
        XCTAssertFalse(selectMenu, "Select mode: long press should not present UIKit menu")
        try qa.press(QAIds.editBarCancel, what: "Edit Bar Cancel exits Select mode") { $0.bool("selecting") == false }
    }

    func testUrlTouchStaleContext() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        try launchTouchFixture(app, qa, core: false)
        _ = try touchFixture(qa, "plain")
        // The scene leaves the front: the card is revoked before any late tap, and stays gone.
        let shown = try holdLink(app, qa, "plain")
        XCUIDevice.shared.press(.home)
        sleep(2)
        app.activate()
        try requireState(app, [.runningForeground], "back after Home")
        let back = try qa.waitState("the card was revoked", timeout: 15) {
            $0.count("url_card_revoked") > shown.count("url_card_revoked")
        }
        XCTAssertEqual(cardEvent(back), "revoked")
        XCTAssertFalse(qa.element(QAIds.urlCardOpen).exists, "Open is still on screen")
        XCTAssertEqual(back.count("url_open"), shown.count("url_open"), "a stale card opened")
        // Rotation changes the geometry: the card goes.
        let rotated = try holdLink(app, qa, "plain")
        XCUIDevice.shared.orientation = .portrait
        let changed = try qa.waitState("rotation revoked the card", timeout: 15) {
            $0.count("url_card_revoked") > rotated.count("url_card_revoked")
        }
        XCTAssertEqual(changed.count("url_open"), rotated.count("url_open"))
        XCUIDevice.shared.orientation = .landscapeLeft
        save("url-touch-stale")
    }

    func testUrlTouchLayout() throws {
        continueAfterFailure = false
        let app = XCUIApplication(bundleIdentifier: "com.shin1ohno.yebisu")
        let qa = QAAx(app)
        for orientation in [UIDeviceOrientation.landscapeLeft, .portrait] {
            try launchTouchFixture(app, qa, core: false)
            XCUIDevice.shared.orientation = orientation
            sleep(2)
            _ = try touchFixture(qa, "osc8")
            let shown = try holdLink(app, qa, "osc8")
            let bounds = try XCTUnwrap(shown.raw["url_card_bounds"] as? [Double], "no url_card_bounds")
            // XCUIElement frames: qa.state `frames` lists only controls pressed through QAAx.
            let terminal = try qa.find(QAIds.terminalInput).frame
            let rect = CGRect(x: bounds[0], y: bounds[1], width: bounds[2], height: bounds[3])
            print("URLTOUCH layout \(orientation.rawValue): card \(rect) terminal \(terminal)")
            XCTAssertTrue(terminal.insetBy(dx: -1, dy: -1).contains(rect), "card \(rect) outside \(terminal)")
            for id in [QAIds.urlCardOpen, QAIds.urlCardCopyPaste, QAIds.urlCardCancel] {
                let frame = try qa.find(id).frame
                XCTAssertGreaterThanOrEqual(frame.height, 44, "\(id) \(frame)")
                XCTAssertTrue(rect.insetBy(dx: -1, dy: -1).contains(frame), "\(id) outside the card")
            }
            XCTAssertEqual(card(shown)["label"] as? Bool, true, "the OSC 8 label is not disclosed")
            save("url-touch-layout-\(orientation.rawValue)")
            try qa.press(QAIds.urlCardCancel, what: "cancelled") { self.cardEvent($0) == "cancelled" }
        }
        XCUIDevice.shared.orientation = .landscapeLeft
    }
}
