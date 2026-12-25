import Foundation
import Testing
@testable import BellKit

/// A press on the Live Activity counts only for a question that had been there
/// for a second.
struct ActivitySightTests {
    private let scratch = Scratch()
    /// The hub is 40 s ahead of this device.
    private let clock = ClockSample(sentMs: start, hubMs: start + 40_020, roundTripMs: 40)

    private func since(_ question: UInt8 = 1, drawn: UInt64 = start, madeAgo: UInt64 = 0) -> ActivitySight.Since {
        ActivitySight.Since(question: byte(question), drawnMs: drawn, madeMs: drawn + 40_000 - madeAgo)
    }

    @Test func aQuestionKeepsItsMomentThroughUpdates() throws {
        let sight = try ActivitySight(folder: scratch.url)
        let first = sight.see(byte(1), madeMs: 10, nowMs: start)
        #expect(first == ActivitySight.Since(question: byte(1), drawnMs: start, madeMs: 10))
        // New numbers beside the same question, drawn by another process.
        #expect(try ActivitySight(folder: scratch.url).see(byte(1), madeMs: 20, nowMs: start + 9_000) == first)
        #expect(sight.see(byte(2), madeMs: 30, nowMs: start + 9_100)?.drawnMs == start + 9_100)
        // The update between two questions, and then the first one again.
        #expect(sight.see(nil, madeMs: 40, nowMs: start + 9_200) == nil)
        #expect(sight.see(byte(2), madeMs: 50, nowMs: start + 9_300)?.drawnMs == start + 9_300)
    }

    @Test func withoutItsFileEveryDrawingCountsAsAChange() throws {
        let sight = try ActivitySight(folder: scratch.url.appendingPathComponent("gone"))
        try FileManager.default.removeItem(at: scratch.url)
        #expect(sight.see(byte(1), madeMs: 10, nowMs: start)?.drawnMs == start)
        #expect(sight.see(byte(1), madeMs: 20, nowMs: start + 9_000)?.drawnMs == start + 9_000)
    }

    @Test(arguments: [(0, false), (300, false), (999, false), (1_000, true), (60_000, true), (-200, false)])
    func aSecondHasToPass(_ after: Int64, _ settled: Bool) {
        let atMs = UInt64(Int64(start) + after)
        let press = ActivityPress(since: since(), atMs: atMs, launchedMs: start - 3_600_000)
        #expect(press.isSettled(for: byte(1), clock: clock) == settled)
        #expect(press.isSettled(for: byte(1), clock: nil) == settled)
        #expect(!press.isSettled(for: byte(2), clock: clock), "the button of another question")
    }

    /// The hub's `now_ms` alone also tells, for example after a file was lost.
    @Test func anUpdateMadeJustNowIsAChange() {
        let press = ActivityPress(since: ActivitySight.Since(question: byte(1), drawnMs: start - 5_000, madeMs: start + 39_500), atMs: start, launchedMs: 0)
        #expect(!press.isSettled(for: byte(1), clock: clock))
        #expect(press.isSettled(for: byte(1), clock: nil))
    }

    /// iOS needs a second or more to start a closed app. The press came before.
    @Test func anAppStartedByThePressCountsFromItsStart() {
        let slow = ActivityPress(since: since(), atMs: start + 2_600, launchedMs: start + 1_200)
        #expect(!slow.isSettled(for: byte(1), clock: clock))
        let later = ActivityPress(since: since(), atMs: start + 2_600, launchedMs: start + 1_600)
        #expect(later.isSettled(for: byte(1), clock: clock))
        // It ran already, or was started for something else a while ago.
        #expect(ActivityPress(since: since(), atMs: start + 1_300, launchedMs: start - 100).isSettled(for: byte(1), clock: clock))
        #expect(ActivityPress(since: since(), atMs: start + 30_000, launchedMs: start + 200).isSettled(for: byte(1), clock: clock))
    }

    @Test func aClockThatWasSetBlocksNoButton() {
        // Set back by an hour after the drawing.
        let back = ActivityPress(since: since(), atMs: start - 3_600_000, launchedMs: 0)
        #expect(back.isSettled(for: byte(1), clock: clock))
        for extreme in [UInt64.min, .max] {
            let press = ActivityPress(since: ActivitySight.Since(question: byte(1), drawnMs: extreme, madeMs: extreme), atMs: .max, launchedMs: .min)
            _ = press.isSettled(for: byte(1), clock: ClockSample(sentMs: .max, hubMs: .min, roundTripMs: .max))
        }
    }

    @Test func aPressWithoutItsMomentIsRefused() {
        #expect(!ActivityPress(since: nil, atMs: start, launchedMs: 0).isSettled(for: byte(1), clock: clock))
        let report = AnswerReport(.unsigned(.justChanged))
        #expect(report.mayAnswerAgain && report.needsNotice && report.body.contains("もう一度"))
    }
}
