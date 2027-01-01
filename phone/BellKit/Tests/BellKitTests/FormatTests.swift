import Foundation
import Testing
@testable import BellKit

/// Limits, requests, the Live Activity and the messages of the watch.
struct FormatTests {
    @Test func everyLimitOfTheCardHoldsOnBothSides() throws {
        let long = { (count: Int) in String(repeating: "a", count: count) }
        let part = { (text: String, header: String, label: String) in
            CardPart(header: header, text: text, choices: [Sample.choice("c1", .deny, label: label)])
        }
        #expect(throws: Never.self) {
            try Sample.card(title: long(96), body: long(900), parts: [part(long(360), long(48), long(96))])
        }
        #expect(throws: BellError.size("title")) { try Sample.card(title: long(97)) }
        #expect(throws: BellError.size("body")) { try Sample.card(body: long(901)) }
        #expect(throws: BellError.size("text")) { try Sample.card(parts: [part(long(361), "", "a")]) }
        #expect(throws: BellError.size("header")) { try Sample.card(parts: [part("", long(49), "a")]) }
        #expect(throws: BellError.size("label")) { try Sample.card(parts: [part("", "", long(97))]) }
        // Bytes, not characters: a kanji takes three.
        #expect(throws: BellError.size("title")) { try Sample.card(title: String(repeating: "質", count: 33)) }
        #expect(throws: BellError.shape("parts")) { try Sample.card(parts: []) }
        #expect(throws: BellError.size("parts")) {
            try Sample.card(kind: .choice, parts: Array(repeating: CardPart(text: "", choices: []), count: 5))
        }
        #expect(throws: BellError.size("choices")) { try Sample.card(kind: .choice, parts: [Sample.picks(9)]) }
        for id in ["", "c 1", "é", "123456789"] {
            #expect(throws: BellError.shape("choice"), "\(id)") {
                try Sample.card(parts: [CardPart(text: "", choices: [Sample.choice(id, .deny)])])
            }
        }
        #expect(throws: BellError.shape("choice")) {
            try Sample.card(parts: [CardPart(text: "", choices: [Sample.choice("c1", .deny), Sample.choice("c1", .allow)])])
        }
        #expect(throws: BellError.shape("need")) { try Sample.card(bodyCut: true) }
    }

    /// Two texts Swift calls equal have different bytes, and so two digests.
    @Test func theDigestCoversBytesAndNotMeaning() throws {
        let (composed, combined) = ("\u{304C}", "\u{304B}\u{3099}")
        #expect(composed == combined)
        #expect(try Sample.card(title: composed).digest != Sample.card(title: combined).digest)
    }

    @Test func identifiersAreExactHex() throws {
        let hex = String(repeating: "0f", count: 16)
        #expect(try QuestionId(hex: hex).hex == hex)
        for bad in [hex.uppercased(), String(hex.dropLast()), hex + "00", "0x" + hex.dropLast(2), String(repeating: "é", count: 16), ""] {
            #expect(throws: BellError.identifier("question"), "\(bad)") { try QuestionId(hex: bad) }
        }
        #expect(Set((0..<100).map { _ in RequestId.random() }).count == 100)
        #expect("\(try QuestionId(hex: hex))" == "question(0f0f0f0f)")
        for bad in ["YQ==", "YR", "Y", "a+b/", "a b", "YQ\n"] { #expect(Base64URL.decode(bad) == nil, "\(bad)") }
        #expect(Base64URL.decode("YQ") == Data("a".utf8))
    }

    @Test func requestsNameThePathsOfTheContract() throws {
        #expect(HubAPI.state(since: 7, wait: .seconds(90)).request.path == "/v1/state?since=7&wait=25")
        #expect(HubAPI.state(since: 7, wait: .seconds(90)).request.timeout == .seconds(35))
        #expect(HubAPI.state().request.path == "/v1/state")
        let host = Sample.host.hex
        let screen = HubAPI.screen(of: "w1:p2/../x ?日", on: Sample.host, since: 3)
        #expect(screen.request.path == "/v1/agents/w1%3Ap2%2F%2E%2E%2Fx%20%3F%E6%97%A5/screen?host=\(host)&since=3")
        let input = try HubAPI.input(.keys(["ctrl+c"]), to: "w1", on: Sample.host, request: byte(3))
        #expect(input.request.path == "/v1/agents/w1/input?host=\(host)")
        #expect(input.request.body == Data(#"{"keys":["ctrl+c"],"request":"\#(String(repeating: "03", count: 16))"}"#.utf8))
        let tokens = PushTokens(environment: .production, alert: Data([0xAB, 0x01]), activity: Data([2]))
        #expect(try HubAPI.register(tokens).request.body == Data(#"{"activity":"02","alert":"ab01","environment":"production"}"#.utf8))
    }

    @Test func repliesAreMeasuredAndRefusalsRead() throws {
        let call = HubAPI.unpair
        #expect(try call.value(of: HubReply(status: 200, body: Data(#"{"v":1,"now_ms":5}"#.utf8))).nowMs == 5)
        #expect(throws: BellError.size("reply")) {
            try call.value(of: HubReply(status: 200, body: Data(repeating: 32, count: BoundedJSON.body + 1)))
        }
        let refusal = HubRefusal(HubReply(status: 429, body: Data(#"{"error":"slow_down"}"#.utf8), retryAfter: 9_999_999))
        #expect(refusal.word == .slowDown && refusal.isTemporary && refusal.retryAfter == 3_600)
        // What a hub says is no text for the screen.
        #expect(HubRefusal(HubReply(status: 500, body: Data(#"{"error":"Tap <b>here</b>"}"#.utf8))).word == nil)
        #expect(HubRefusal(HubReply(status: 502, body: Data("<html>".utf8))).word == nil)
    }

    @Test func evidenceCountsOnlyWhenItIsTheCards() throws {
        let card = try Sample.card(evidence: "git push origin main")
        let reply = { (card: Card, evidence: String) in
            HubReply(status: 200, body: try JSONSerialization.data(withJSONObject: [
                "v": 1, "card": JSONSerialization.jsonObject(with: BoundedJSON.encode(card)), "evidence": evidence, "now_ms": start,
            ]))
        }
        let call = HubAPI.evidence(for: card)
        #expect(try call.value(of: reply(card, "git push origin main")).text == "git push origin main")
        #expect(throws: BellError.digest) { try call.value(of: reply(card, "git push --force")) }
        #expect(throws: BellError.digest) { try call.value(of: reply(Sample.card(title: "other"), "git push origin main")) }
        #expect(try HubAPI.card(card.question).value(of: reply(card, "")) == card)
        #expect(throws: BellError.shape("card")) { try HubAPI.card(byte(9)).value(of: reply(card, "")) }
    }

    @Test func theActivityShowsNumbersWhenTheSealStaysShut() throws {
        let key = SoftwareSealKey(hub: Sample.host, key: .init())
        let card = try Sample.card()
        let state = { (card: Card, key: SoftwareSealKey) in
            let detail = try JSONSerialization.data(withJSONObject: [
                "v": 1, "card": JSONSerialization.jsonObject(with: BoundedJSON.encode(card)), "now_ms": start, "more_hosts": 2,
                "hosts": [["name": "pro-dev", "waiting": 1, "working": 2, "finished": 0, "reachable": true]],
            ])
            return FleetContent(seq: 4, waiting: 1, working: 2, finished: 0, sealed: try seal(detail, to: key.publicKey, purpose: .activity))
        }
        let view = FleetView.of(try state(card, key), keys: [key], isStale: false)
        #expect(view.detail?.card == card && view.detail?.moreHosts == 2)
        #expect(view.buttons == [.choice(card.choices[1]), .choice(card.choices[0])], "denying comes first")
        #expect(view.subject == .card(card) && view.buttonsBesideCutText == [.choice(card.choices[1])], "only denying")
        let stale = FleetView.of(try state(card, key), keys: [key], isStale: true)
        #expect(stale.buttons.isEmpty && stale.subject == .card(card))
        let over = FleetView.of(try state(card, key), keys: [key], isStale: false) { $0 == card.question }
        #expect(over.buttons.isEmpty && over.subject == .numbers)
        for (hubNowMs, shown) in [(card.expiresMs - 1, true), (card.expiresMs, false)] {
            let view = FleetView.of(try state(card, key), keys: [key], isStale: false, hubNowMs: hubNowMs)
            #expect(view.buttons.isEmpty != shown)
        }
        let shut = FleetView.of(try state(card, .init(hub: Sample.host, key: .init())), keys: [key], isStale: false)
        #expect(shut.detail == nil && shut.buttons.isEmpty && shut.counts == FleetCounts(waiting: 1, working: 2))
        #expect(shut.subject == .numbers)
        // A question answered here leaves the activity before the hub's next push,
        // which must still count as newer.
        let settled = try #require(try state(card, key).without(card.question, keys: [key]))
        #expect(settled.state == FleetContent(seq: 4, waiting: 0, working: 2, finished: 0))
        #expect(settled.date.timeIntervalSince1970 == Double(start / 1_000) + 0.5)
        #expect(try state(card, key).without(byte(9), keys: [key]) == nil)
        #expect(settled.state.without(card.question, keys: [key]) == nil)
        // Only what fits a button: the rest opens the app.
        let four = try Sample.card(kind: .choice, parts: [Sample.picks(4)])
        #expect(FleetView.of(try state(four, key), keys: [key], isStale: false).buttons == [.open])
        // ActivityKit must be able to decode whatever arrives.
        let odd = try JSONDecoder().decode(FleetContent.self, from: Data(#"{"seq":"x","waiting":-1,"working":2}"#.utf8))
        #expect(odd == FleetContent(seq: 0, waiting: 0, working: 2, finished: 0))
    }

    @Test func theWatchAndThePhoneUnderstandEachOther() async throws {
        let card = try Sample.card()
        let envelope = try await AnswerSigning(signer: SoftwareSigner(presence: nil)).sign(
            #require(card.answer(picking: "c1")), for: card, on: .watchApp, gate: .unlockedWatch, nowMs: start
        )
        let proof = try await WatchProof.signed(by: SoftwareSigner(presence: nil), for: Sample.host, nowMs: start)
        let requests: [WatchRequest] = [
            .refresh, .refreshAs(proof), .enrol(name: "Watch", everyday: "a", seal: "b"), .answer(envelope),
        ]
        for request in requests { #expect(try WatchWire.request(from: WatchWire.encode(request)) == request) }

        var inbox = QuestionInbox()
        let body = String(repeating: "\"", count: 900)
        let cards = try (1...60).map { try Sample.card(UInt8($0), body: body, askedMs: start + UInt64($0)) }
        inbox.take(Sample.state(cards), askedAt: inbox.ask())
        let questions = WatchQuestions(inbox, of: Sample.host, hubNowMs: start + 9_000)
        #expect(questions.entries.count + questions.more == 60 && questions.entries.count > 10)
        #expect(questions.entries.first?.card == cards[0] && questions.ageMs == 9_000 && questions.hub == Sample.host)
        let replies: [WatchReply] = [
            .questions(questions), .enrolled(device: Sample.device, hub: Sample.host), .refused(.needsPhone),
            .answered(WatchResult(AnswerReport(.decided(.applied)), for: card.question)),
            .answered(WatchResult(AnswerReport(.undecided), for: card.question)),
        ]
        for reply in replies {
            let data = try WatchWire.encode(reply)
            #expect(data.count <= WatchWire.limit)
            #expect(try WatchWire.reply(from: data) == reply)
        }
        #expect(throws: BellError.size("json")) { try WatchWire.request(from: Data(repeating: 32, count: 70_000)) }
    }
}
