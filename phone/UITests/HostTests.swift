import UIKit
import XCTest

/// The real app against the real host program on the same Mac, led by
/// scripts/bell/phone_e2e.py.
///
/// The script knows the agents and judges the outcome; this test is the owner's
/// eyes and fingers. It gets one order after the other from a folder that both
/// can read, and writes down what the app showed (scripts/bell/phone_lab/desk.py).
/// It finds a question by its words and a button by its label, as a person does.
final class HostTests: PageTestCase {
    /// What the owner does next. Which fields it has depends on `do`.
    private struct Order: Decodable {
        let `do`: String
        /// The pairing code, as `yebisu-bell pair` shows it.
        var link: String?
        /// Stands in for Apple's token.
        var token: String?
        /// Words that only one waiting question has.
        var mark: String?
        /// The label of the button to press.
        var tap: String?
        var words: String?
    }

    /// What the app showed after an order.
    private struct Seen: Encodable {
        var digits: String?
        var status: String?
        var buttons: [String]?
        var hints: [String]?
        var texts: [String]?
    }

    private struct Failure: Error, CustomStringConvertible {
        let description: String
    }

    /// The Home Screen, the banners and the system's own questions.
    @MainActor private var springboard: XCUIApplication { XCUIApplication(bundleIdentifier: "com.apple.springboard") }

    @MainActor private var allowNotices: XCUIElement {
        springboard.buttons.matching(NSPredicate(format: "label == %@ OR label == %@", "許可", "Allow")).firstMatch
    }

    @MainActor
    func testTheOwnerAnswers() throws {
        guard let path = ProcessInfo.processInfo.environment["YEBISU_DESK"] else {
            throw XCTSkip("scripts/bell/phone_e2e.py runs this test beside a host program.")
        }
        let folder = URL(fileURLWithPath: path, isDirectory: true)
        let app = XCUIApplication()
        // Where the buttons of the open page stood while it could be answered.
        var places: [String: CGRect] = [:]
        try write(Seen(), to: folder, as: 0)
        var number = 0
        while true {
            number += 1
            let order = try next(number, in: folder)
            try write(try follow(order, number, in: app, places: &places), to: folder, as: number)
            if order.do == "end" { return }
        }
    }

    // MARK: The desk

    @MainActor
    private func next(_ number: Int, in folder: URL) throws -> Order {
        let file = folder.appendingPathComponent("order-\(number).json")
        let end = Date(timeIntervalSinceNow: 180)
        while !FileManager.default.fileExists(atPath: file.path) {
            guard Date() < end else { throw Failure(description: "The script gave no order \(number)") }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        return try JSONDecoder().decode(Order.self, from: Data(contentsOf: file))
    }

    private func write(_ seen: Seen, to folder: URL, as number: Int) throws {
        // Atomic: the script sees the whole file or none.
        try JSONEncoder().encode(seen).write(to: folder.appendingPathComponent("seen-\(number).json"), options: .atomic)
    }

    private func need(_ value: String?, _ name: String) throws -> String {
        guard let value else { throw Failure(description: "The order lacks \(name)") }
        return value
    }

    @MainActor
    private func follow(_ order: Order, _ number: Int, in app: XCUIApplication, places: inout [String: CGRect]) throws -> Seen {
        switch order.do {
        case "start": return try start(app, token: need(order.token, "token"))
        case "pair": return try pair(with: need(order.link, "link"), in: app)
        case "list": return listAfterPairing(in: app)
        case "open": return try open(question: need(order.mark, "mark"), number, in: app, places: &places)
        case "press":
            if let words = order.words { send(words, in: app) } else { choose(try need(order.tap, "tap"), in: app) }
            return end(number, in: app)
        case "strike":
            // Where the button was, whatever is there now, and without waiting.
            guard let place = places[try need(order.tap, "tap")] else { throw Failure(description: "No such button was there") }
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: place.midX, dy: place.midY)).tap()
            return Seen()
        case "status": return end(number, in: app)
        case "leave":
            XCUIDevice.shared.press(.home)
            return Seen()
        case "notice": return notice(number)
        case "front":
            app.activate()
            toList(of: app)
            read("待っているエージェントはありません。", in: app)
            return Seen(status: "待っているエージェントはありません。")
        case "end":
            app.terminate()
            return Seen()
        default: throw Failure(description: "Unknown order \(order.do)")
        }
    }

    // MARK: Pairing

    /// Starts the app, closing it first. It shows the list, or the pairing page
    /// while it has no hub.
    @MainActor
    private func start(_ app: XCUIApplication, token: String) -> Seen {
        app.launchArguments = ["-pushToken", token, "-AppleLanguages", "(ja)", "-AppleLocale", "ja_JP"]
        app.launch()
        let first = app.buttons.matching(NSPredicate(format: "identifier == %@ OR identifier == %@", QA.settings, QA.scan)).firstMatch
        XCTAssertTrue(first.waitForExistence(timeout: Self.patience), "The app shows no page")
        return Seen(status: first.identifier)
    }

    /// Hands the code to the app as it starts, in place of the camera. Typing it
    /// took this Simulator longer than the minute for which a code is good: its
    /// first keyboard alone needs a quarter of that.
    @MainActor
    private func pair(with link: String, in app: XCUIApplication) -> Seen {
        app.launchArguments += ["-pairLink", link]
        app.launch()
        let label = see(QA.digits, in: app).label
        keepScreenshot("host-digits")
        return Seen(digits: label)
    }

    /// The digits were typed at the host. The app asks whether it may show notices,
    /// and iOS asks the person.
    @MainActor
    private func listAfterPairing(in app: XCUIApplication) -> Seen {
        let isAsked = allowNotices.waitForExistence(timeout: Self.patience)
        if isAsked { allowNotices.tap() }
        see(QA.settings, in: app)
        keepScreenshot("host-list")
        return Seen(status: isAsked ? "notices allowed" : "nobody asked about notices")
    }

    // MARK: Questions

    @MainActor
    private func toList(of app: XCUIApplication) {
        // On a slow machine iOS may ask only now.
        if allowNotices.exists { allowNotices.tap() }
        let settings = find(QA.settings, in: app)
        for _ in 0..<4 where !(settings.exists && settings.isHittable) {
            let back = app.navigationBars.buttons.element(boundBy: 0)
            if back.waitForExistence(timeout: 5) { back.tap() }
            _ = settings.waitForExistence(timeout: 3)
        }
        see(QA.settings, in: app)
    }

    @MainActor
    private func choices(in app: XCUIApplication) -> XCUIElementQuery {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH %@", QA.choice("")))
    }

    @MainActor
    private func open(
        question mark: String, _ number: Int, in app: XCUIApplication, places: inout [String: CGRect]
    ) throws -> Seen {
        toList(of: app)
        let row = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", mark)).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: Self.patience), "No question with \(mark) in the list")
        for _ in 0..<6 where !row.isHittable { list(of: app).swipeUp(velocity: .slow) }
        row.tap()
        let choices = choices(in: app)
        XCTAssertTrue(choices.firstMatch.waitForExistence(timeout: Self.patience), "The page of \(mark) has no buttons")
        read(mark, in: app)
        places = [:]
        var labels: [String] = []
        for index in 0..<choices.count {
            let button = choices.element(boundBy: index)
            // One that allows something dangerous waits until the whole text was there.
            XCTAssertTrue(
                button.wait(for: \.isEnabled, toEqual: true, timeout: Self.patience), "The page of \(mark) takes no answer"
            )
            // An option's label goes on with its explanation.
            labels.append(button.label)
            places[button.label] = button.frame
        }
        let hints = app.staticTexts.matching(identifier: QA.hint).allElementsBoundByIndex.map(\.label)
        keepScreenshot("host-\(number)-question")
        return Seen(buttons: labels, hints: hints)
    }

    @MainActor
    private func choose(_ label: String, in app: XCUIApplication) {
        let button = choices(in: app).matching(NSPredicate(format: "label BEGINSWITH %@", label)).firstMatch
        for _ in 0..<6 where !(button.exists && button.isHittable) { app.swipeUp(velocity: .slow) }
        XCTAssertTrue(button.wait(for: \.isEnabled, toEqual: true, timeout: Self.patience), "\(label) cannot be pressed")
        button.tap()
    }

    @MainActor
    private func send(_ words: String, in app: XCUIApplication) {
        let field = reach(QA.words, in: app)
        field.tap()
        field.typeText(words)
        press(QA.sendWords, in: app)
    }

    /// Waits until the page says how the answer ended. What it says while an answer
    /// is on its way has the same name.
    @MainActor
    private func end(_ number: Int, in app: XCUIApplication) -> Seen {
        let final = NSPredicate(format: "identifier == %@ AND NOT label CONTAINS %@", QA.status, "送っています")
        let status = app.staticTexts.matching(final).firstMatch
        XCTAssertTrue(status.waitForExistence(timeout: Self.patience), "The page never says how it ended")
        keepScreenshot("host-\(number)-end")
        return Seen(status: status.label)
    }

    // MARK: Notices

    /// Whatever notice appears now. It is only written down: a Simulator without
    /// Apple's push service may show it differently from a phone, or not at all.
    @MainActor
    private func notice(_ number: Int) -> Seen {
        let banner = springboard.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier == %@", "NotificationShortLookView")).firstMatch
        var texts: [String] = []
        if banner.waitForExistence(timeout: 15) {
            texts.append(banner.label)
            texts += banner.staticTexts.allElementsBoundByIndex.map(\.label)
        }
        keepScreenshot("host-\(number)-notice")
        return Seen(texts: texts)
    }
}
