import Foundation
import Testing
@testable import BellKit

/// The promises of docs/bell-api.md that no recorded reply shows.
struct ApiTests {
    /// The document itself, so that a word or a number changed there fails here.
    private static func document() throws -> String {
        let root = (0..<5).reduce(URL(fileURLWithPath: #filePath)) { url, _ in url.deletingLastPathComponent() }
        return try String(contentsOf: root.appendingPathComponent("docs/bell-api.md"), encoding: .utf8)
    }

    /// The code words of the second column of the table of refusals.
    private static func words() throws -> [(statuses: String, words: [String])] {
        let text = try document()
        let from = try #require(text.range(of: "### Refusals")?.upperBound)
        let to = try #require(text.range(of: "\n## Pairing")?.lowerBound)
        return text[from..<to].split(separator: "\n").filter { $0.hasPrefix("| 4") || $0.hasPrefix("| 5") }.map { row in
            let cells = row.split(separator: "|", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
            return (cells[1], cells[2].split(separator: ",").map { $0.trimmingCharacters(in: CharacterSet(charactersIn: " `")) })
        }
    }

    private func refusal(_ status: Int, _ word: String, retryAfter: Int? = nil) -> HubRefusal {
        HubRefusal(HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8), retryAfter: retryAfter))
    }

    @Test func everyWordOfTheDocumentIsKnownAndNoOther() throws {
        let rows = try Self.words()
        #expect(rows.count >= 14)
        let written = Set(rows.flatMap(\.words))
        #expect(written == Set(HubRefusal.Word.allCases.map(\.rawValue)))
        for (statuses, words) in rows {
            for status in statuses.split(separator: ",").compactMap({ Int($0.trimmingCharacters(in: .whitespaces)) }) {
                for word in words {
                    let refusal = refusal(status, word)
                    #expect(refusal.word?.rawValue == word)
                    #expect(refusal.message.hasSuffix("。") && !refusal.message.contains(word))
                }
            }
        }
    }

    @Test func aRefusalSaysWhatToDo() {
        #expect(refusal(429, "slow_down", retryAfter: 12).message.contains("12秒"))
        #expect(refusal(429, "slow_down", retryAfter: 61).message.contains("2分"))
        #expect(refusal(429, "slow_down").message.contains("少し待ってから"))
        // Too much was sent, or too much would have come back.
        #expect(refusal(413, "too_large").message != refusal(502, "too_large").message)
        // A word of a newer hub: the status has to be enough.
        #expect(refusal(503, "asleep").word == nil && refusal(503, "asleep").isTemporary)
        #expect(refusal(503, "asleep").message != refusal(400, "asleep").message)
        // Only these say that nothing was done.
        #expect([408, 429, 503].allSatisfy { refusal($0, "busy").didNothing })
        #expect([500, 502, 504].allSatisfy { !refusal($0, "internal").didNothing })
    }

    @Test func onlyThreeCallsMayHaveALongReply() throws {
        #expect(try Self.document().contains("1,258,291 bytes"))
        #expect(BoundedJSON.longReply == 1_258_291 && BoundedJSON.body == 65_536)
        let card = try Sample.card()
        let long = [
            HubAPI.evidence(for: card).request, HubAPI.card(card.question).request, HubAPI.changes(card.question).request,
            HubAPI.screen(of: "w1", on: Sample.host).request,
        ]
        #expect(long.allSatisfy { $0.maxReply == BoundedJSON.longReply })
        let short = try [
            HubAPI.ping.request, HubAPI.state().request, HubAPI.unpair.request, HubAPI.challenge(for: Sample.device).request,
            HubAPI.register(PushTokens(environment: .production)).request,
            HubAPI.input(.keys(["up"]), to: "w1", on: Sample.host, request: byte(1)).request,
        ]
        #expect(short.allSatisfy { $0.maxReply == BoundedJSON.body })
    }

    /// The largest reply the host sends must pass, and one byte more must not.
    @Test func aLongReplyIsReadToItsLastByte() throws {
        let call = HubAPI.changes(byte(1))
        let line = #"{"kind":"context","old":1,"new":1,"text":"\#(String(repeating: "x", count: 480))"}"#
        let head = #"{"v":1,"base":"1a2b3c4d5e6f","total":1,"truncated":true,"files":[{"path":"a","status":"modified","#
            + #""added":0,"removed":0,"truncated":true,"lines":["#
        let lines = [String](repeating: line, count: 2_300).joined(separator: ",")
        let body = head + lines + "]}]}"
        let whole = Data((body + String(repeating: " ", count: BoundedJSON.longReply - body.utf8.count)).utf8)
        #expect(whole.count == BoundedJSON.longReply)
        #expect(try call.value(of: HubReply(status: 200, body: whole)).files[0].lines.count == 2_300)
        #expect(throws: BellError.size("reply")) { try call.value(of: HubReply(status: 200, body: whole + Data(" ".utf8))) }
    }

    @Test func anotherVersionIsRefusedInEveryReply() throws {
        let done = HubAPI.unpair
        for body in [#"{"v":2,"now_ms":5}"#, #"{"now_ms":5}"#] {
            #expect(throws: (any Error).self, "\(body)") { try done.value(of: HubReply(status: 200, body: Data(body.utf8))) }
        }
        let pong = Data(#"{"v":2,"hub":"\#(Sample.host.hex)","now_ms":5}"#.utf8)
        #expect(throws: BellError.version) { try HubAPI.ping.value(of: HubReply(status: 200, body: pong)) }
        // A newer hub may say more.
        let more = Data(#"{"v":1,"hub":"\#(Sample.host.hex)","now_ms":5,"mood":"good"}"#.utf8)
        #expect(try HubAPI.ping.value(of: HubReply(status: 200, body: more)).nowMs == 5)
    }

    /// The table of docs/bell-contract.md, "Conventions". The devices refuse a card
    /// that holds one of these, and the app takes them out of what it signs.
    @Test func hiddenCharactersAreThoseOfTheContract() throws {
        let root = (0..<5).reduce(URL(fileURLWithPath: #filePath)) { url, _ in url.deletingLastPathComponent() }
        let text = try String(contentsOf: root.appendingPathComponent("docs/bell-contract.md"), encoding: .utf8)
        let from = try #require(text.range(of: "```text\nU+00AD")?.lowerBound)
        let block = text[from...].dropFirst("```text\nU+".count).prefix { $0 != "`" }
        let ranges = try block.split(whereSeparator: \.isWhitespace).map { word in
            let ends = try word.split(separator: "-").map { try #require(UInt32($0, radix: 16)) }
            return try #require(ends.first)...#require(ends.last)
        }
        #expect(ranges.count == 19)
        for scalar in (UInt32(0)...0x10FFFF).lazy.compactMap(Unicode.Scalar.init) {
            // A line feed is the choice of whoever asks.
            let isControl = scalar.properties.generalCategory == .control
            let isHidden = isControl || ranges.contains { $0.contains(scalar.value) }
            if SafeText.isPlain(scalar) == isHidden { Issue.record("U+\(String(scalar.value, radix: 16))") }
        }
    }

    // MARK: Results

    @Test func startedIsShownLikeApplied() throws {
        let decided = Data(#"""
            {"v":1,"request":"\#((byte(2) as RequestId).hex)","question":"\#((byte(1) as QuestionId).hex)",
             "result":"started","detail":null,"now_ms":1798104301500}
            """#.utf8)
        let outcome = try BoundedJSON.decode(Decision.self, from: decided).outcome
        #expect(outcome == .started && outcome.endsQuestion == .answered)
        let report = AnswerReport(.decided(outcome))
        #expect(report.tone == .success && !report.mayAnswerAgain && !report.needsNotice)
        #expect(report.title == AnswerReport(.decided(.applied)).title && report.body == "エージェントが再開しました。")
        #expect(try JSONDecoder().decode(Outcome.self, from: BoundedJSON.encode(outcome)) == .started)
    }

    @Test(arguments: ["paused", "", "Applied", "applied_later", "other"])
    func aResultOfANewerHostIsNeverASuccess(_ word: String) throws {
        let outcome = try JSONDecoder().decode(Outcome.self, from: Data(#"{"result":"\#(word)","detail":null}"#.utf8))
        let report = AnswerReport(.decided(outcome))
        #expect(report.tone == .caution && report.needsNotice && !report.mayAnswerAgain)
        #expect(report.body.contains("端末"))
        #expect(outcome.endsQuestion == nil)
        // The question is blocked until a later state still lists it.
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card()]), askedAt: inbox.ask())
        inbox.sending(byte(1))
        let earlier = inbox.ask()
        inbox.took(report, for: byte(1))
        #expect(inbox.item(byte(1))?.standing == .undecided)
        try inbox.take(Sample.state([Sample.card()], rev: 2), askedAt: earlier)
        #expect(inbox.item(byte(1))?.standing == .undecided)
        try inbox.take(Sample.state([Sample.card()], rev: 3), askedAt: inbox.ask())
        #expect(inbox.item(byte(1))?.standing == .open)
    }

    // MARK: A state that was cut

    @Test func aCutStateEndsNothingAndNamesWhatItLeftOut() throws {
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card(1), Sample.card(2)]), askedAt: inbox.ask())
        let agent = Agent(id: "w1", name: "claude", place: "yebisu", state: .waiting, sinceMs: start, questions: [byte(1), byte(3)])
        let host = FleetHost(host: Sample.host, name: "pro-dev", epoch: byte(7), reachable: true, agents: [agent])
        let cut = try HubState(rev: 2, nowMs: start, cards: [Sample.card(1)], hosts: [host], cut: true)
        inbox.take(cut, askedAt: inbox.ask())
        #expect(Set(inbox.open.map(\.question)) == [byte(1), byte(2), byte(3)])
        #expect(inbox.item(byte(3))?.standing == .incomplete && inbox.isCut)
        #expect(FeedNotice(inbox, status: .online, hubNowMs: start) == .tooMany)
        // The next whole state has the last word.
        try inbox.take(Sample.state([Sample.card(1)], rev: 3), askedAt: inbox.ask())
        #expect(inbox.open.map(\.question) == [byte(1)] && !inbox.isCut)
        #expect(FeedNotice(inbox, status: .online, hubNowMs: start) == nil)
    }

    @Test func aCutStateBringsBackNoQuestionThatWasDecided() throws {
        var inbox = QuestionInbox()
        try inbox.take(Sample.state([Sample.card(1)]), askedAt: inbox.ask())
        inbox.took(AnswerReport(.decided(.applied)), for: byte(1))
        let agent = Agent(id: "w1", name: "claude", place: "yebisu", state: .waiting, sinceMs: start, questions: [byte(1)])
        let host = FleetHost(host: Sample.host, name: "pro-dev", epoch: byte(7), reachable: true, agents: [agent])
        inbox.take(HubState(rev: 2, nowMs: start, cards: [], hosts: [host], cut: true), askedAt: inbox.ask())
        #expect(inbox.open.isEmpty)
    }

    // MARK: Cards

    @Test func aCutPlanNeedsOnlyWhatItsCardSays() async throws {
        let plan = try Sample.card(kind: .plan, bodyCut: true)
        #expect(try BoundedJSON.decode(Card.self, from: BoundedJSON.encode(plan)) == plan)
        #expect(NoticeCategory.of(plan) == .approve && !plan.isGrave)
        let allow = try #require(plan.answer(picking: "c1"))
        #expect(try AnswerSigning.level(of: allow, for: plan, on: .notice, gate: .unlockedDevice) == .unlocked)
        #expect(throws: SigningFailure.needsUnlock) { try AnswerSigning.level(of: allow, for: plan, on: .notice, gate: .none) }
        // Nobody can scroll in an activity, so there it can only be refused.
        #expect(Offers.of(plan, on: .activity).buttons.allSatisfy { !$0.allows })
        // A lasting permission stays what it is.
        #expect(throws: BellError.shape("need")) {
            try Sample.card(kind: .plan, bodyCut: true, parts: [CardPart(text: "", choices: [Sample.choice("c1", .allowMore)])])
        }
        for kind in Card.Kind.allCases where kind != .plan {
            #expect(throws: BellError.shape("need"), "\(kind)") { try Sample.card(kind: kind, bodyCut: true) }
        }
    }

    @Test func whatCanOnlyBeRefusedIsRefusedFromTheNotice() throws {
        let part = CardPart(text: "実行できません。", choices: [Sample.choice("c2", .deny)])
        #expect(try NoticeCategory.of(Sample.card(parts: [part])) == .deny)
        #expect(try NoticeCategory.of(Sample.card(parts: [part], reply: .none)) == .denyNoReply)
        #expect(try NoticeCategory.of(Sample.card(kind: .choice, parts: [part])) == .open)
        let strict = CardPart(text: "", choices: [Sample.choice("c2", .deny, .unlocked)])
        #expect(try NoticeCategory.of(Sample.card(parts: [strict])) == .open)
    }
}
