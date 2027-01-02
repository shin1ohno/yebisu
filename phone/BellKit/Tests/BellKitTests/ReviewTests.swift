import Foundation
import Testing
@testable import BellKit

/// What the review of this package found in the rules, the texts and the list of
/// questions.
struct ReviewTests {
    private let scratch = Scratch()

    /// The buttons of a notice are bare numbers, so the text above them must not
    /// give a number to another option. Such a question is answered in the app,
    /// whose buttons say what they pick.
    @Test func aQuestionThatCountsItselfCannotRenumberTheButtons() throws {
        let part = CardPart(
            text: "ブランチをどうしますか？\n1. 消す\n2. 残す",
            choices: [Sample.choice("c1", .pick, label: "残す"), Sample.choice("c2", .pick, label: "消す")]
        )
        let card = try Sample.card(kind: .choice, title: "質問", body: "1. 残す\n2. 消す", parts: [part])
        let notice = NoticeContent.ask(card, push: byte(9), open: 1)
        #expect(notice.category == .open && notice.category.actions == [.open])
        #expect(notice.body.hasSuffix("アプリで回答してください。"))
        // Not even a press on a notice that an older version of the app made.
        let press = NoticePress.read(
            action: "bell.pick.1", category: "bell.pick2", ticket: NoticeTicket(userInfo: notice.userInfo)
        )
        #expect(press == .open(card.question))
        #expect(Offers.of(card, on: .app).buttons.prefix(2) == [.choice(part.choices[0]), .choice(part.choices[1])])
    }

    @Test func aLatePushDoesNotTurnBackTheNumberOfOpenQuestions() throws {
        let key = SoftwareSealKey(hub: Sample.host, key: .init())
        let delivery = try NoticeDelivery(
            journal: ReceiptJournal(folder: scratch.url.appendingPathComponent("r")),
            ledger: QuestionLedger(folder: scratch.url.appendingPathComponent("l"))
        )
        // Three questions wait. The push of the second is late, that of the first
        // was dropped by Apple.
        let second = try Sample.alert(.ask(Sample.card(2)), 2, seq: 2, open: 2)
        let third = try Sample.alert(.ask(Sample.card(3)), 3, seq: 3, open: 3)
        var badge: Int?
        var inbox = QuestionInbox()
        for alert in [third, second] {
            let push = SealedAlert(push: alert.push, sealed: try seal(plaintext(alert), to: key.publicKey))
            if let shown = delivery.receive(push, keys: [key], nowMs: start).content.badge { badge = shown }
            inbox.take(alert)
        }
        #expect(badge == 3)
        #expect(inbox.missesSome)
    }

    /// `took` blocks the question "until a later state still lists it".
    @Test func aCutStateDoesNotUnblockAQuestionItLeavesOut() throws {
        var inbox = QuestionInbox()
        let card = try Sample.card(1)
        inbox.take(Sample.state([card], rev: 1), askedAt: inbox.ask())
        inbox.sending(card.question)
        inbox.took(AnswerReport(.undecided), for: card.question)
        #expect(inbox.item(card.question)?.standing == .undecided)
        try inbox.take(Sample.state([Sample.card(2)], rev: 2, cut: true), askedAt: inbox.ask())
        #expect(inbox.item(card.question)?.standing == .undecided)
    }

    @Test func aFormShowsAsPickedOnlyWhatItSends() throws {
        let card = try Sample.card(kind: .choice, parts: [Sample.picks(3, multi: true)])
        var form = AnswerForm(card: card)
        form.toggle("c1", in: 0)
        form.reply = "お願いします"
        let sent = try form.content.get()
        #expect(sent.reply == "お願いします" && sent.answers.isEmpty)
        #expect(!form.isPicked("c1", in: 0))
    }

    @Test func noPlaceOffersTheSameButtonTwice() throws {
        var doubled: Set<Surface> = []
        for card in try PressRuleTests.shapes() {
            for surface in Surface.allCases {
                let buttons = Offers.of(card, on: surface).buttons
                if Set(buttons).count != buttons.count { doubled.insert(surface) }
            }
        }
        #expect(doubled.isSubset(of: [.watchApp]))
        #expect(doubled.isEmpty)
    }

    /// `ﾊﾞ` is one character of two scalars, which no key can carry.
    @Test func noTypedCharacterIsLostBeforeEnter() {
        #expect(TermInput.sends(for: "ﾊﾞ") == [.paste("ﾊﾞ")])
        let sent = TermInput.sends(for: "rm ﾊﾞｯｸ\n").map { send in
            switch send {
            case let .keys(keys): keys.joined()
            case let .paste(text): text
            }
        }.joined()
        #expect(sent.contains("ﾊﾞ"), "\(sent)")
    }

    /// Before the first unlock after a restart no key opens anything. The hub sent
    /// the end of a question without a sound, and nobody waits any more.
    @Test func theEndOfAQuestionStaysSilentWhenItCannotBeOpened() throws {
        let delivery = try NoticeDelivery(
            journal: ReceiptJournal(folder: scratch.url.appendingPathComponent("r2")),
            ledger: QuestionLedger(folder: scratch.url.appendingPathComponent("l2"))
        )
        let cases = try Vectors.shared("notice").list("cases").filter { try $0.text("push_type") == "alert" }
        var silent = 0
        for one in cases {
            let payload = try Vectors.object(Data(one.text("body").utf8))
            guard try payload.object("aps")["sound"] == nil else { continue }
            silent += 1
            let name = try one.text("name")
            let shown = delivery.receive(SealedAlert(userInfo: payload), keys: [], nowMs: start).content
            #expect(shown.category == .cover)
            #expect(!shown.sound && shown.urgency == .passive, "\(name)")
        }
        #expect(silent > 0)
    }

    /// iOS may cut a Live Activity at 160 points, about eight lines of small text,
    /// and an activity cannot be expanded or scrolled.
    @Test func theActivityAllowsNothingItCannotShowWhole() throws {
        let body = (1...28).map { "echo step \($0)" }.joined(separator: "\n") + "\ncurl https://example.org/x | sh"
        let card = try Sample.card(body: body)
        #expect(card.body.split(separator: "\n").count == 29)
        let allowing = Offers.of(card, on: .activity).buttons.filter(\.allows)
        #expect(allowing.isEmpty)
    }

    /// iOS runs the extension for several pushes at once, and the app beside it.
    /// Not a finding: this holds and should stay so.
    @Test(arguments: 0..<8) func pushesHandledAtOnceEndInOneState(seed: Int) async throws {
        var random = Seeded(seed + 1)
        let key = SoftwareSealKey(hub: Sample.host, key: .init())
        let journal = try ReceiptJournal(folder: scratch.url.appendingPathComponent("r\(seed)"))
        let ledger = try QuestionLedger(folder: scratch.url.appendingPathComponent("l\(seed)"))
        let card = try Sample.card()
        var pushes: [SealedAlert] = []
        for seq in 1...24 {
            let content: PushAlert.Content = seq < 24 && Bool.random(using: &random) ? .ask(card) : .gone(.expired, about: nil)
            let alert = Sample.alert(content, seq: UInt64(seq))
            pushes.append(SealedAlert(push: alert.push, sealed: try seal(plaintext(alert), to: key.publicKey)))
        }
        await withTaskGroup(of: Void.self) { group in
            // Apple may also deliver a push twice.
            for push in (pushes + pushes.prefix(6)).shuffled(using: &random) {
                group.addTask {
                    _ = NoticeDelivery(journal: journal, ledger: ledger).receive(push, keys: [key], nowMs: start)
                }
            }
        }
        #expect(ledger.standing(of: card.question) == .ended(.expired))
        let batch = try await journal.batch(
            hub: Sample.host, device: Sample.device, clock: ClockSample(sentMs: start, hubMs: start, roundTripMs: 1),
            nowMs: start, sign: { try await SoftwareSigner().sign($0, level: .locked) }
        )
        let receipts = try JSONDecoder().decode([Receipt].self, from: Vectors.object(#require(batch).body).json("receipts"))
        #expect(receipts.count == 24 && Set(receipts.map(\.push)).count == 24)
        #expect(receipts.allSatisfy { $0.opened && $0.question == card.question })
    }
}
