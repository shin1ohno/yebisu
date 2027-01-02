import Foundation
import Testing
@testable import BellKit

struct WaitingSummaryTests {
    private let day: UInt64 = 86_400_000

    private func inbox(_ cards: [Card], nowMs: UInt64 = start, reachable: Bool = true) -> QuestionInbox {
        var inbox = QuestionInbox()
        inbox.take(Sample.state(cards, nowMs: nowMs, reachable: reachable), askedAt: inbox.ask())
        return inbox
    }

    @Test func itCountsAllAndListsTheOldest() throws {
        let cards = try (1...6).map { try Sample.card(UInt8($0), title: "q\($0)", askedMs: start + UInt64($0)) }
        let now = WaitingSummary.timeline(inbox(cards), lastPush: nil, clock: nil, nowMs: start + 60_000)[0]
        #expect(now.summary.waiting == 6)
        #expect(now.summary.rows.map(\.title) == (1...4).map { "許可の確認: q\($0)" })
        #expect(now.summary.rows[0].origin == "claude · yebisu · pro-dev" && !now.summary.rows[0].hostUnreachable)
        #expect(now.summary.heard == Date(timeIntervalSince1970: Double(start) / 1_000))
        let away = WaitingSummary.timeline(inbox(cards, reachable: false), lastPush: nil, clock: nil, nowMs: start)
        #expect(away[0].summary.rows.map(\.hostUnreachable) == [true, true, true, true])
        #expect(WaitingSummary.timeline(QuestionInbox(), lastPush: nil, clock: nil, nowMs: start)[0].summary
            == WaitingSummary(waiting: 0, rows: [], heard: nil))
    }

    /// A widget is drawn ahead of time, so it must know when a question expires.
    @Test func aQuestionLeavesWhenItExpires() throws {
        let cards = [try Sample.card(1), try Sample.card(2, askedMs: start + 1_000)]
        // This device's clock is an hour ahead.
        let clock = ClockSample(sentMs: start + 3_600_000, hubMs: start, roundTripMs: 0)
        let line = WaitingSummary.timeline(inbox(cards), lastPush: nil, clock: clock, nowMs: start + 3_600_000)
        #expect(line.map(\.summary.waiting) == [2, 1, 0])
        let first = Double(start + 3_600_000) / 1_000
        #expect(line.map { $0.date.timeIntervalSince1970 - first } == [0, 86_400, 86_401])
        #expect(line[0].summary.heard == Date(timeIntervalSince1970: first))
    }

    @Test func anOldOrIncompletePictureIsRenewed() throws {
        let known = inbox([try Sample.card()])
        let old = WaitingSummary.oldMs
        let isOutdated = { (inbox: QuestionInbox, push: QuestionStore.LastPush?, nowMs: UInt64) in
            WaitingSummary.isOutdated(inbox, lastPush: push, clock: nil, nowMs: nowMs)
        }
        #expect(!isOutdated(known, nil, start + old) && isOutdated(known, nil, start + old + 1))
        #expect(!isOutdated(known, .init(atMs: start + old, sentMs: start), start + old + 1), "the hub just sent something")
        #expect(isOutdated(known, .init(atMs: start + old, sentMs: nil), start + old + 1), "somebody else did")
        #expect(!isOutdated(known, nil, start - 5_000), "a clock that was set back")
        #expect(isOutdated(QuestionInbox(), nil, start))
        // Apple kept only the last of two pushes.
        var short = known
        short.take(Sample.alert(.ask(try Sample.card(2)), 2, seq: 9, open: 3))
        #expect(isOutdated(short, nil, start))
    }

    @Test func theGalleryShowsSomething() {
        let sample = WaitingSummary.sample(nowMs: start)
        #expect(sample.waiting > 3 && sample.rows.count == 4)
    }

    @Test func theDevicesTimeOfSomethingTheHubDated() {
        let clock = ClockSample(sentMs: 1_000, hubMs: 5_100, roundTripMs: 200)
        #expect(clock.deviceMs(atHub: 5_100) == 1_100 && clock.hubMs(atDevice: 1_100) == 5_100)
        #expect(ClockSample(sentMs: 0, hubMs: 9_000, roundTripMs: 0).deviceMs(atHub: 4) == 0)
        let wild = ClockSample(sentMs: .max, hubMs: 0, roundTripMs: .max)
        #expect(wild.deviceMs(atHub: .max) == UInt64(Int64.max))
    }
}
