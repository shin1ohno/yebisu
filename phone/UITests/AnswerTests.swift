import XCTest

/// Answers from the pages, decided by the sample hub, which decides like a host.
final class AnswerTests: PageTestCase {
    private static let taken = "回答しました"

    @MainActor
    func testAllowEndsTheQuestion() {
        let app = open("approval")
        press("choice.c1", in: app)
        expectStatus(Self.taken, in: app)
        // Nothing is left to press for a question that is over.
        XCTAssertFalse(find("choice.c1", in: app).exists)
        XCTAssertFalse(find("choice.c2", in: app).exists)
        XCTAssertFalse(find(QA.words, in: app).exists)
    }

    @MainActor
    func testADangerousPermissionWaitsForTheWholeText() {
        let app = open("highrisk")
        // The command is short: its end is on the screen at once.
        press("choice.c1", in: app)
        expectStatus(Self.taken, in: app)
    }

    @MainActor
    func testALastingPermissionWaitsForTheLoadedChange() {
        let app = open("diff")
        read("+++ b/src/設定.rs", in: app)
        // The change fits a phone's screen; if not, its end has to be seen.
        for _ in 0..<4 where !see("choice.c3", in: app).isEnabled { app.swipeUp(velocity: .slow) }
        press("choice.c3", in: app)
        expectStatus(Self.taken, in: app)
    }

    @MainActor
    func testOneTapPicksAnOption() {
        let app = open("choice")
        press("choice.c2", in: app)
        expectStatus(Self.taken, in: app)
    }

    @MainActor
    func testAFormIsSentWhenEveryPartHasAnAnswer() {
        let app = open("parts")
        expectEnabled(QA.sendForm, false, in: app)
        press("choice.a2", in: app)
        expectEnabled(QA.sendForm, false, in: app)
        for id in ["choice.b1", "choice.b3"] {
            reach(id, in: app).tap()
        }
        expectEnabled(QA.sendForm, in: app)
        keepScreenshot("detail-parts-filled")
        press(QA.sendForm, in: app)
        expectStatus(Self.taken, in: app)
    }

    @MainActor
    func testWordsAreSentByTheirButtonOnly() {
        let app = open("text")
        let field = see(QA.words, in: app)
        field.tap()
        field.typeText("ありません。\nテストも実行してください。")
        // The return key wrote a new line and sent nothing.
        expectEnabled(QA.sendWords, in: app)
        keepScreenshot("detail-text-filled")
        press(QA.sendWords, in: app)
        expectStatus(Self.taken, in: app)
    }

    @MainActor
    func testWrittenWordsTakeThePlaceOfThePermission() {
        let app = open("approval")
        let field = see(QA.words, in: app)
        field.tap()
        field.typeText("develop")
        see(QA.sendWords, in: app)
        // Allowing now would drop the words.
        XCTAssertFalse(find("choice.c1", in: app).exists)
        find(QA.clearWords, in: app).tap()
        see("choice.c1", in: app)
        XCTAssertFalse(find(QA.sendWords, in: app).exists)
    }

    @MainActor
    func testSomebodyAtTheTerminalWasFaster() {
        let app = open("closed")
        press("choice.c1", in: app)
        expectStatus("回答は使われませんでした", in: app)
        read("端末で先に回答されていました。", in: app)
        XCTAssertFalse(find("choice.c1", in: app).exists)
        keepScreenshot("result-too-late")
    }

    @MainActor
    func testWithoutAHostTheAnswerMayBeGivenAgain() {
        let app = open("offline")
        press("choice.c1", in: app)
        expectStatus("回答できませんでした", in: app)
        expectEnabled("choice.c1", in: app)
        keepScreenshot("result-not-sent")
    }

    @MainActor
    func testTheListLeadsToAQuestionAndOnToTheNext() {
        let app = open("list")
        reach(Self.question("push"), in: app, inside: list(of: app)).tap()
        press("choice.c1", in: app)
        expectStatus(Self.taken, in: app)
        // The oldest open question waits for words.
        see(QA.nextQuestion, in: app).tap()
        read("ほかに直すところはありますか？", in: app)
        see(QA.words, in: app)
    }

    @MainActor
    func testAQuestionOfAHostOutOfReachCannotBeAnswered() {
        let app = open("list")
        reach(Self.question("delete"), in: app, inside: list(of: app)).tap()
        expectStatus("今は回答できません", in: app)
        XCTAssertFalse(find("choice.c1", in: app).exists)
    }
}

final class PairingTests: PageTestCase {
    /// Well-formed, and good for nothing but the sample.
    static let link = "https://192.168.1.10:7444/pair#t=\(String(repeating: "A", count: 43))&fp=\(String(repeating: "a", count: 64))"

    @MainActor
    func testAPastedCodePairsThisDevice() {
        let app = open("pairing")
        let field = reach(QA.code, in: app)
        expectEnabled(QA.pair, false, in: app)
        field.tap()
        field.typeText(Self.link)
        reach(QA.pair, in: app).tap()
        let digits = see(QA.digits, in: app)
        // Read one by one.
        XCTAssertNotNil(digits.label.range(of: "確認番号( [0-9]){6}$", options: .regularExpression), digits.label)
        read("待っているエージェントはありません。", in: app)
    }

    @MainActor
    func testAnotherCodeIsRefusedInWords() {
        let app = open("pairing", ["-pairLink", "https://example.com/"])
        read("yebisu-bell のペアリングコードではありません。", in: app)
        app.buttons["もう一度試す"].firstMatch.tap()
        see(QA.code, in: app)
    }

    @MainActor
    func testUnpairingLeadsBackToPairing() {
        let app = open("empty")
        see(QA.settings, in: app).tap()
        reach(QA.unpair, in: app).tap()
        let confirm = app.buttons.matching(
            NSPredicate(format: "label == %@ AND identifier != %@", "このデバイスの登録を解除", QA.unpair)
        ).firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: Self.patience))
        confirm.tap()
        see(QA.scan, in: app)
    }
}
