import Foundation
import Testing
@testable import BellKit

struct ReceiptJournalTests {
    private let scratch = Scratch()
    private let signer = SoftwareSigner()
    private let clock = ClockSample(sentMs: start, hubMs: start + 1_500, roundTripMs: 40)

    private func batch(_ journal: ReceiptJournal, at nowMs: UInt64 = start, limit: Int = 256) async throws -> ReceiptBatch? {
        try await journal.batch(
            hub: Sample.host, device: Sample.device, clock: clock, nowMs: nowMs, limit: limit,
            sign: { try await signer.sign($0, level: .locked) }
        )
    }

    private func receipts(_ batch: ReceiptBatch?) throws -> [Receipt] {
        guard let batch else { return [] }
        return try JSONDecoder().decode([Receipt].self, from: Vectors.object(batch.body).json("receipts"))
    }

    @Test func aPushIsReportedWithTheTimeItArrived() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        try journal.begin(byte(1), at: start)
        // Until it was opened, or the extension must be dead, it is not sent.
        #expect(try await batch(journal, at: start + 10) == nil)
        try journal.finish(byte(1), question: byte(5), opened: true, at: start + 90)
        let sent = try await batch(journal, at: start + 100)
        #expect(try receipts(sent) == [Receipt(push: byte(1), question: byte(5), event: .received, atMs: start, opened: true, surface: .extension)])
        journal.acknowledge(try #require(sent))
        #expect(journal.waiting == 0)
        #expect(try await batch(journal) == nil)
    }

    @Test func anExtensionThatDiedIsReportedAsUnopened() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        try journal.begin(byte(1), at: start)
        let sent = try receipts(try await batch(journal, at: start + ReceiptJournal.unfinishedMs))
        #expect(sent.map(\.opened) == [false] && sent.map(\.question) == [nil])
        // Also when the clock was set back meanwhile.
        #expect(try await batch(journal, at: start - 3_600_000)?.count == 1)
    }

    /// Whatever the clocks did meanwhile, nothing waits for much longer than an
    /// extension may run, and nothing is sent while one runs.
    @Test(arguments: [-90_000, -60_000, -59_999, -1, 0, 1, 59_999, 60_000, 90_000] as [Int64])
    func anUnfinishedReceiptWaitsForItsExtension(ageMs: Int64) async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        try journal.begin(byte(1), at: start)
        let sent = try await batch(journal, at: UInt64(Int64(start) + ageMs))
        #expect((sent != nil) == (ageMs.magnitude >= ReceiptJournal.unfinishedMs))
    }

    @Test func refusedReceiptsAreKeptAndCounted() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        for index in 1...3 as ClosedRange<UInt8> {
            try journal.note(.shown, push: byte(index), question: byte(5), surface: .app, at: start + UInt64(index))
        }
        let first = try #require(try await batch(journal, limit: 1))
        let rest = try await journal.batch(
            hub: Sample.host, device: Sample.device, clock: clock, nowMs: start, skipping: [first],
            sign: { try await signer.sign($0, level: .locked) }
        )
        #expect(try receipts(rest).map(\.push) == [byte(2), byte(3)])
        journal.putAside(first)
        #expect(journal.waiting == 2 && journal.refused == 1)
        // The same push again, and its receipt is refused again.
        try journal.note(.shown, push: byte(1), question: byte(5), surface: .app, at: start + 9)
        journal.putAside(try #require(try await batch(journal, limit: 3)))
        #expect(journal.waiting == 0 && journal.refused == 3)
        // Another process reads the same folder.
        let later = try ReceiptJournal(folder: scratch.url)
        #expect(try await batch(later) == nil && later.refused == 3)
        later.offerRefusedAgain()
        #expect(later.refused == 0)
        #expect(try receipts(try await batch(later)).map(\.atMs) == [start + 1, start + 2, start + 3])
    }

    @Test func aRepeatedEventKeepsItsFirstTime() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        for offset in [0, 50, 900] as [UInt64] {
            try journal.begin(byte(1), at: start + offset)
            try journal.finish(byte(1), question: byte(5), opened: true, at: start + offset)
            try journal.note(.shown, push: byte(1), question: byte(5), surface: .app, at: start + 10 + offset)
        }
        #expect(try receipts(try await batch(journal)).map(\.atMs) == [start, start + 10])
    }

    @Test func aReceiptThatChangedOnTheWayIsSentAgain() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        try journal.begin(byte(1), at: start)
        let early = try #require(try await batch(journal, at: start + 70_000))
        try journal.finish(byte(1), question: byte(5), opened: true, at: start + 70_001)
        journal.acknowledge(early)
        #expect(try receipts(try await batch(journal)).map(\.opened) == [true])
    }

    @Test func aFileLostInAPowerCutStillCounts() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        let push: PushId = byte(1)
        try Data().write(to: scratch.url.appendingPathComponent("\(push.hex).received"))
        try Data("{".utf8).write(to: scratch.url.appendingPathComponent("\(push.hex).shown"))
        try Data("x".utf8).write(to: scratch.url.appendingPathComponent("other"))
        let sent = try receipts(try await batch(journal))
        #expect(Set(sent.map(\.event)) == [.received, .shown] && sent.allSatisfy { $0.push == push && !$0.opened })
        #expect(sent.allSatisfy { $0.atMs > start - 86_400_000 * 365 })
        #expect(journal.waiting == 2, "a file that says nothing goes")
    }

    @Test func manyReceiptsGoInBoundedBatches() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        var random = Seeded(7)
        var expected: Set<PushId> = []
        for index in 0..<600 {
            let push = try random.id(PushId.self)
            expected.insert(push)
            try journal.note(.pressed, push: push, question: random.id(), surface: .watchApp, at: start + UInt64(600 - index))
        }
        var seen: [Receipt] = []
        while let batch = try await batch(journal) {
            #expect(batch.count <= 256 && batch.body.count <= 64 * 1024)
            seen += try receipts(batch)
            journal.acknowledge(batch)
        }
        #expect(seen.count == 600 && Set(seen.map(\.push)) == expected)
        #expect(seen.map(\.atMs) == seen.map(\.atMs).sorted(), "oldest first")
    }

    /// Crashes, repeats and lost replies at random: every push arrives at the hub
    /// at least once, and the hub never sees two different times for one event.
    @Test(arguments: 0..<12) func nothingIsLostWhateverHappens(seed: Int) async throws {
        var random = Seeded(seed + 1)
        let folder = scratch.url.appendingPathComponent("\(seed)")
        var journal = try ReceiptJournal(folder: folder)
        var hub: [String: UInt64] = [:]
        var arrived: Set<PushId> = []
        var nowMs = start
        for step in 0..<120 {
            // The wall clock may jump, also back.
            nowMs = nowMs &+ UInt64.random(in: 0..<9_000, using: &random) &- (step % 17 == 0 ? 5_000 : 0)
            switch Int.random(in: 0..<6, using: &random) {
            case 0, 1:
                let push = try random.id(PushId.self)
                try journal.begin(push, at: nowMs)
                arrived.insert(push)
                if Bool.random(using: &random) { try journal.finish(push, question: random.id(), opened: true, at: nowMs) }
            case 2: journal = try ReceiptJournal(folder: folder)
            default:
                guard let batch = try await batch(journal, at: nowMs, limit: 5) else { continue }
                for receipt in try receipts(batch) {
                    let key = "\(receipt.push.hex)\(receipt.event)"
                    #expect(hub[key] == nil || hub[key] == receipt.atMs)
                    hub[key] = receipt.atMs
                }
                // The reply of the hub is lost one time in three.
                if Int.random(in: 0..<3, using: &random) > 0 { journal.acknowledge(batch) }
            }
        }
        while let batch = try await batch(journal, at: .max) {
            for receipt in try receipts(batch) { hub["\(receipt.push.hex)\(receipt.event)"] = receipt.atMs }
            journal.acknowledge(batch)
        }
        #expect(Set(hub.keys) == Set(arrived.map { "\($0.hex)received" }))
    }

    @Test func theClockOffsetSurvivesAnyClock() {
        let sample = ClockSample(sentMs: 1_000, hubMs: 5_000, roundTripMs: 101)
        #expect(sample.offsetMs == 3_950 && sample.errorMs == 51)
        #expect(sample.hubMs(atDevice: 2_000) == 5_950)
        for (sent, hub, trip) in [(UInt64.max, 0, UInt64.max), (0, .max, 0), (.max, .max, .max), (0, 0, .max)] as [(UInt64, UInt64, UInt64)] {
            let sample = ClockSample(sentMs: sent, hubMs: hub, roundTripMs: trip)
            _ = (sample.offsetMs, sample.errorMs, sample.hubMs(atDevice: .max), sample.hubMs(atDevice: 0))
        }
    }
}
