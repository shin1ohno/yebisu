#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Testing
@testable import BellKit

/// What the notification extension does with a push.
struct NoticeTests {
    private let scratch = Scratch()
    private let key = SoftwareSealKey(hub: Sample.host, key: .init())

    private func delivery() throws -> (NoticeDelivery, ReceiptJournal, QuestionLedger) {
        let journal = try ReceiptJournal(folder: scratch.url.appendingPathComponent("receipts"))
        let ledger = try QuestionLedger(folder: scratch.url.appendingPathComponent("ledger"))
        return (NoticeDelivery(journal: journal, ledger: ledger), journal, ledger)
    }

    private func push(_ alert: PushAlert) throws -> SealedAlert {
        SealedAlert(push: alert.push, sealed: try seal(plaintext(alert), to: key.publicKey))
    }

    @Test func aQuestionShowsWhatIsAskedAndWhere() throws {
        let (delivery, _, _) = try delivery()
        let card = try Sample.card(title: "Bash", body: "git push origin main")
        let (content, alert) = try delivery.receive(push(Sample.alert(.ask(card), open: 3)), keys: [key], nowMs: start)
        #expect(content.title == "許可の確認: Bash")
        #expect(content.subtitle == "claude · yebisu · pro-dev")
        #expect(content.body == "このコマンドを実行しますか？\ngit push origin main")
        #expect(content.category == .approve && content.urgency == .timeSensitive && content.sound)
        #expect(content.badge == 3)
        #expect(alert?.content == .ask(card))
    }

    @Test func optionsAreNumberedAsTheButtonsAre() throws {
        let part = Sample.picks(3)
        let listed = "1. 案1: 速い\n2. 案2\n3. 案3: 小さい"
        let explained = try Sample.card(kind: .choice, title: "質問", body: listed, parts: [part])
        #expect(NoticeText.body(explained, category: .pick3) == "どれを使いますか？\n\(listed)")
        #expect(NoticeText.title(explained) == "質問")
        let own = "どれを使いますか？\n1. 案1\n2. 案2\n3. 案3"
        // A list that numbers something else must not stand beside the buttons.
        let wrong = [
            "", "1. 案2\n2. 案1\n3. 案3", "1. 案1\n2. 案2", "1. 案1\n2. 案2\n3. 案3\n4. 案4", "1. 案1\n2. 案2\n3. 案33",
            "説明\n1. 案1\n2. 案2\n3. 案3\n（1）案3", "① 案3\n1. 案1\n2. 案2\n3. 案3", " 2. 案1\n1. 案1\n2. 案2\n3. 案3",
        ]
        for body in wrong {
            let card = try Sample.card(kind: .choice, body: body, parts: [part])
            #expect(NoticeText.body(card, category: .pick3) == own, "\(body)")
        }
    }

    @Test func aNoticeSaysWhereElseToAnswer() throws {
        let body = { (card: Card) in NoticeText.body(card, category: .of(card)) }
        let risky = try Sample.card(parts: [Sample.permission(.presence)])
        #expect(body(risky).hasSuffix("許可するにはアプリを開いてください。"))
        let terminal = try Sample.card(parts: [CardPart(text: "?", choices: [])], reply: .none)
        #expect(body(terminal).hasSuffix("端末で回答してください。"))
        let several = try Sample.card(kind: .choice, body: "", parts: [Sample.picks(2), CardPart(header: "試験", text: "どれ？", choices: [])])
        #expect(body(several) == "【保存先】どれを使いますか？\n【試験】どれ？\n1. 案1\n2. 案2\nアプリで回答してください。")
    }

    @Test func aGapCannotHideTheEndOfACommand() throws {
        for gap in [String(repeating: "\n", count: 800), String(repeating: " ", count: 700), String(repeating: "\n   ", count: 200)] {
            let card = try Sample.card(body: "ls\(gap)&& scp -r ./secrets host:")
            let body = NoticeText.body(card, category: .approve)
            #expect(body.utf8.count < 120 && body.hasSuffix("&& scp -r ./secrets host:"))
            #expect(body.contains("⋮") || body.contains("…"))
        }
        let usual = "if x {\n        y()\n\n}"
        #expect(SafeText.withoutGaps(usual) == usual)
    }

    @Test func aPushOlderThanItsQuestionsLifeOffersNothing() throws {
        let (delivery, _, _) = try delivery()
        let card = try Sample.card()
        let push = try push(Sample.alert(.ask(card)))
        // This device's clock is two hours ahead of the hub's.
        let clock = ClockSample(sentMs: start + 7_200_000, hubMs: start, roundTripMs: 0)
        let category = { (nowMs: UInt64, clock: ClockSample?) in
            delivery.receive(push, keys: [key], nowMs: nowMs, clock: clock).content.category
        }
        #expect(category(card.expiresMs + 3_600_000, clock) == .approve)
        #expect(category(card.expiresMs + 7_200_000, clock) == .gone)
        #expect(category(card.expiresMs + 7_200_000, nil) == .approve)
    }

    @Test func aBriefCanOnlyBeOpened() throws {
        let (delivery, _, _) = try delivery()
        let brief = try Brief(title: "質問", body: "長い質問…", hostName: "pro-dev", agent: "codex", place: "yebisu")
        let alert = Sample.alert(.askBriefly(brief))
        let (content, _) = try delivery.receive(push(alert), keys: [key], nowMs: start)
        #expect(content.category == .open && content.body == "長い質問…")
        let ticket = NoticeTicket(userInfo: content.userInfo)
        #expect(ticket.question == alert.question && ticket.card == nil)
    }

    @Test func aLatePushCannotReopenAQuestion() throws {
        let (delivery, _, ledger) = try delivery()
        let card = try Sample.card()
        let ask = try push(Sample.alert(.ask(card), seq: 4))
        let gone = try push(Sample.alert(.gone(.answeredAtTerminal, about: nil), seq: 5, open: 0))
        let ended = delivery.receive(gone, keys: [key], nowMs: start).content
        #expect(ended.category == .gone && ended.urgency == .passive && !ended.sound && ended.title == "端末で回答済み")
        let late = delivery.receive(ask, keys: [key], nowMs: start + 5).content
        #expect(late.category == .gone && late.title == "端末で回答済み" && !late.sound)
        #expect(ledger.standing(of: card.question) == .ended(.answeredAtTerminal))
    }

    @Test func aPushThatDoesNotOpenShowsACoverAndLeavesAReceipt() async throws {
        let (delivery, journal, _) = try delivery()
        let alert = try Sample.alert(.ask(Sample.card()))
        let sealed = try push(alert)
        let stranger = SoftwareSealKey(hub: Sample.host, key: .init())
        let (content, opened) = delivery.receive(sealed, keys: [stranger], nowMs: start)
        #expect(content == .cover(push: alert.push) && opened == nil)
        #expect(content.body == "エージェントが待っています" && content.category.actions.isEmpty)
        // A broken key beside the right one silences nothing.
        #expect(delivery.receive(sealed, keys: [stranger, key], nowMs: start).content.category == .approve)
        // A push that names another push than its sealed text, or carries none.
        let swapped = SealedAlert(push: byte(0x77), sealed: sealed.sealed)
        #expect(delivery.receive(swapped, keys: [key], nowMs: start).content.category == .cover)
        #expect(delivery.receive(SealedAlert(userInfo: [:]), keys: [key], nowMs: start).content.category == .cover)
        #expect(journal.waiting == 2)
    }

    /// The host sends a question silently when it was withdrawn and has come back.
    @Test func aQuestionIsAsLoudAsItsPush() throws {
        let (delivery, _, _) = try delivery()
        let alert = Sample.alert(.ask(try Sample.card()), open: 1)
        let sealed = try #require(try push(alert).sealed)
        let shown = { (quiet: Bool) in
            delivery.receive(SealedAlert(push: alert.push, sealed: sealed, isQuiet: quiet), keys: [key], nowMs: start).content
        }
        let (loud, quiet) = (shown(false), shown(true))
        #expect(loud.sound && loud.urgency == .timeSensitive)
        #expect(!quiet.sound && quiet.urgency == .passive)
        // Everything else stays, the buttons as well.
        #expect((quiet.title, quiet.body) == (loud.title, loud.body))
        #expect((quiet.category, quiet.userInfo) == (loud.category, loud.userInfo))
    }

    @Test func aCoverIsAsLoudAsItsPush() throws {
        let (delivery, _, _) = try delivery()
        let cover = { (aps: [String: Any]) in
            delivery.receive(SealedAlert(userInfo: ["aps": aps, "sealed": "x"]), keys: [key], nowMs: start).content
        }
        let loud = cover(["interruption-level": "time-sensitive", "sound": "default"])
        #expect(loud.sound && loud.urgency == .timeSensitive && loud.body == "エージェントが待っています")
        let quiet = cover(["interruption-level": "passive"])
        #expect(!quiet.sound && quiet.urgency == .passive && quiet.category == .cover)
        #expect(quiet.body == "エージェントの状態が変わりました")
        // Whoever does not say so wants to be heard.
        #expect(cover([:]).sound && cover(["interruption-level": 1]).sound)
    }

    @Test func onlyTheNewestPushSetsTheBadge() throws {
        let (delivery, _, ledger) = try delivery()
        let badge = { (alert: PushAlert) in try delivery.receive(push(alert), keys: [key], nowMs: start).content.badge }
        #expect(try badge(Sample.alert(.ask(Sample.card(1)), 1, seq: 10, open: 1)) == 1)
        #expect(try badge(Sample.alert(.ask(Sample.card(2)), 2, seq: 12, open: 2)) == 2)
        #expect(try badge(Sample.alert(.gone(.answered, about: nil), 3, seq: 11, open: 1)) == nil)
        // The same push twice, and what the host decided, change nothing.
        try ledger.noteEnded(byte(1), .answered)
        #expect(try badge(Sample.alert(.ask(Sample.card(2)), 2, seq: 12, open: 2)) == 2)
        #expect(try badge(Sample.alert(.gone(.answered, about: nil), 2, seq: 100, open: 0)) == 0)
    }

    @Test func onlyTheTwoShapesOfAnAlertAreRead() throws {
        let card = try Sample.card()
        let brief = try Brief(title: "t", body: "b", hostName: "h", agent: "a", place: "p")
        var plain = try Vectors.object(plaintext(Sample.alert(.ask(card))))
        let read = { (plain: [String: Any]) in
            try BoundedJSON.decode(PushAlert.self, from: JSONSerialization.data(withJSONObject: plain))
        }
        #expect(throws: Never.self) { try read(plain) }
        let cardJSON = try JSONSerialization.jsonObject(with: BoundedJSON.encode(card))
        let briefJSON = try JSONSerialization.jsonObject(with: BoundedJSON.encode(brief))
        let changes: [[String: Any]] = [
            ["brief": briefJSON], ["result": "answered"], ["card": NSNull()], ["type": "gone"], ["type": "gone", "result": "answered"],
            ["v": 2], ["question": String(repeating: "ab", count: 16)], ["type": "x"], ["open": -1], ["seq": "1"],
            ["card": cardJSON, "type": "gone", "result": "expired"],
        ]
        for change in changes {
            #expect(throws: (any Error).self, "\(change.keys)") { try read(plain.merging(change) { $1 }) }
        }
        // A word of a newer hub still ends the question.
        plain.merge(["type": "gone", "result": "paused", "card": NSNull()]) { $1 }
        #expect(try read(plain).content == .gone(.withdrawn, about: nil))
    }

    /// Any mix of pushes, in any order and also twice, ends in the same state:
    /// the one of the highest number.
    @Test(arguments: 0..<30) func theOrderOfPushesDoesNotMatter(seed: Int) throws {
        var random = Seeded(seed + 1)
        let card = try Sample.card()
        let alerts = (1...6).map { seq in
            Sample.alert(Bool.random(using: &random) ? .ask(card) : .gone(random.one([.answered, .expired]), about: nil), seq: UInt64(seq))
        }
        let ledger = try QuestionLedger(folder: scratch.url.appendingPathComponent("\(seed)"))
        for alert in (alerts + alerts.prefix(3)).shuffled(using: &random) { try ledger.note(alert) }
        let expected: QuestionLedger.Standing = switch alerts[5].content {
        case let .gone(reason, _): .ended(reason)
        default: .asked
        }
        #expect(ledger.standing(of: card.question) == expected)
        // What the host decided outweighs every push, also a later one.
        try ledger.noteEnded(card.question, .withdrawn)
        #expect(try ledger.note(Sample.alert(.ask(card), seq: .max)) == .ended(.withdrawn))
        #expect(ledger.ended() == [card.question: .withdrawn])
    }

    @Test func theLedgerForgetsOldQuestions() throws {
        let ledger = try QuestionLedger(folder: scratch.url)
        try ledger.note(Sample.alert(.gone(.answered, about: nil)))
        ledger.prune(now: Date())
        #expect(ledger.standing(of: byte(1)) != nil)
        ledger.prune(now: Date().addingTimeInterval(QuestionLedger.keep + 60))
        #expect(ledger.standing(of: byte(1)) == nil)
        // Files nobody here wrote do no harm.
        try Data().write(to: scratch.url.appendingPathComponent("nonsense"))
        #expect(ledger.ended().isEmpty)
    }

    /// No push, however it is made, takes the notice away or offers what its card
    /// does not have.
    @Test(arguments: 0..<20) func damagedPushesNeverDoHarm(seed: Int) throws {
        var random = Seeded(seed + 1)
        let (delivery, _, _) = try delivery()
        let alert = try Sample.alert(.ask(Sample.card()))
        let good = try #require(try push(alert).sealed)
        for _ in 0..<20 {
            var bytes = Array(good.utf8)
            for _ in 0...2 { bytes[Int.random(in: 0..<bytes.count, using: &random)] = random.one(Array("Aa0-_=%\u{0}".utf8)) }
            let sealed = random.one([String(decoding: bytes, as: UTF8.self), String(good.dropLast(random.one([1, 2, 40]))), random.text(upTo: 40)])
            guard sealed != good else { continue }
            #expect(delivery.receive(SealedAlert(push: alert.push, sealed: sealed), keys: [key], nowMs: start).content.category == .cover)
        }
        let long = String(repeating: "A", count: Seal.maxText + 1)
        #expect(throws: BellError.size("sealed")) { try Seal.open(long, purpose: .alert, with: key) }
    }
}
