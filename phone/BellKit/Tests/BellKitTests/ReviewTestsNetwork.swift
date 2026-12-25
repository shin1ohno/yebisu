import Foundation
import Synchronization
import Testing
@testable import BellKit

/// What the review of this package found in the calls and the receipts.
struct ReviewTestsNetwork {
    private let time = VirtualTime()
    private let scratch = Scratch()

    private func client(_ hub: StrictHub, _ signer: any AnswerSigner = SoftwareSigner()) throws -> HubClient {
        let paired = PairedHub(
            hub: Sample.host, device: Sample.device, fingerprint: try #require(Fingerprint(String(repeating: "ab", count: 32))),
            addresses: AddressBook(["https://10.0.0.1:1", "https://10.0.0.2:1"])
        )
        return HubClient(paired, signer: signer, transport: hub, pace: time.pace)
    }

    /// The phone's clock was half a minute behind when the app first reached the
    /// hub, and has been put right since. The app has kept running.
    @Test func aReceiptIsSentWithAClockSampleThatIsStillTrue() async throws {
        let hub = StrictHub(time)
        let client = try client(hub)
        let journal = try ReceiptJournal(folder: scratch.url)
        time.setWall(start - 30_000)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        time.setWall(start)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        // The next call has noticed it: the clock also tells which question expired.
        #expect(await client.clock.map { abs($0.offsetMs) <= Int64($0.errorMs) + 1 } == true)
        let arrivedMs = hub.nowMs
        try journal.note(.shown, push: byte(1), question: byte(1), surface: .app, at: time.pace.wallMs())
        #expect(try await time.run { try await client.upload(journal) }.sent == 1)
        let batch = try Vectors.object(try #require(hub.state.withLock { $0.batches.first }))
        let clock = try JSONDecoder().decode(ClockSample.self, from: batch.json("clock"))
        let receipt = try #require(JSONDecoder().decode([Receipt].self, from: batch.json("receipts")).first)
        let recorded = Int64(receipt.atMs) + clock.offsetMs
        #expect(abs(recorded - Int64(arrivedMs)) <= 1_000 + Int64(clock.errorMs), "\(recorded - Int64(arrivedMs)) ms off")
    }

    @Test func aFaceIDPromptLeftOpenDoesNotUnpairTheDevice() async throws {
        let hub = StrictHub(time)
        let client = try client(hub, SlowSigner(time: time, slow: .presence))
        let failure = try await time.run { () -> (any Error)? in
            do {
                _ = try await client.elevate()
                return nil
            } catch {
                return error
            }
        }
        #expect(hub.state.withLock { $0.signIns } == 2, "the hub knows the device well")
        #expect(failure == nil, "a new proof was made and taken")
    }

    @Test func anAppSuspendedWhileItSignsInIsStillPaired() async throws {
        let hub = StrictHub(time)
        let feed = HubFeed(client: try client(hub, SlowSigner(time: time, slow: .locked)), pace: time.pace)
        let time = time
        try await time.run {
            await feed.start()
            try await time.sleep(.seconds(120))
            await feed.stop()
        }
        var snapshots = feed.snapshots.makeAsyncIterator()
        let status = await snapshots.next()?.status
        #expect(status == .online)
    }

    @Test func aReceiptBegunAfterTheUploadBeganIsNotSentUnfinished() async throws {
        let journal = try ReceiptJournal(folder: scratch.url)
        // `HubClient.upload` reads the clock first and the folder after.
        let nowMs = start
        try journal.begin(byte(1), at: start + 1)
        let batch = try await journal.batch(
            hub: Sample.host, device: Sample.device, clock: ClockSample(sentMs: start, hubMs: start, roundTripMs: 1),
            nowMs: nowMs, sign: { try await SoftwareSigner().sign($0, level: .locked) }
        )
        #expect(batch == nil)
    }

    /// Away from home: the address of the home network swallows everything, and
    /// the VPN is up one second after the press woke the app.
    @Test func aSilentAddressDoesNotSlowTheOthersDown() async throws {
        struct Away: HubTransport {
            let hub: FakeHub
            func send(_ request: HubRequest, to address: String) async throws -> HubReply {
                if address == "vpn", hub.time.now < .seconds(1) { throw TransportFailure.notConnected }
                return try await hub.send(request, to: address)
            }
        }
        let card = try Sample.card()
        let envelope = try await AnswerSigning(signer: SoftwareSigner()).sign(
            #require(card.answer(picking: "c2")), for: card, on: .notice, gate: .none, nowMs: start
        )
        var needed: [Duration] = []
        for addresses in [["vpn"], ["home", "vpn"]] {
            let time = VirtualTime()
            let hub = FakeHub(time, ["home": [.silent], "vpn": [.works(.milliseconds(50))]])
            let sender = AnswerSender(transport: Away(hub: hub), pace: time.pace)
            let report = try await time.run { await sender.send(envelope, to: addresses) }.report
            #expect(report.end == .decided(.applied))
            needed.append(time.now)
        }
        #expect(needed[1] <= needed[0] + .seconds(1), "\(needed)")
    }

    @Test func aRequestThatIOSCancelledAfterItArrivedCountsAsTyped() async throws {
        let hub = StrictHub(time)
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        hub.state.withLock { $0.cancelsInput = true }
        let call = try HubAPI.input(.keys(["enter"]), to: "w1", on: Sample.host, request: byte(3))
        #expect(try await time.run { try await client.call(call) } == .probablyTyped)
        #expect(hub.state.withLock { $0.typed.count } == 1)
    }

    /// "Receipts are kept on the device until the hub acknowledges them." A hub
    /// that refuses all of them has a fault of its own, not one bad receipt.
    @Test func aHubThatRefusesEveryBatchCostsNoReceipt() async throws {
        let hub = StrictHub(time)
        let client = try client(hub)
        let journal = try ReceiptJournal(folder: scratch.url)
        for index in 1...40 {
            try journal.note(.shown, push: byte(UInt8(index)), question: byte(1), surface: .app, at: start + UInt64(index))
        }
        hub.state.withLock { $0.refusesReceipts = true }
        _ = try? await time.run { try await client.upload(journal) }
        hub.state.withLock { $0.refusesReceipts = false }
        #expect(journal.waiting == 40)
        #expect(hub.state.withLock { $0.uploads } < 30, "and it is not asked about every single one")
    }

    @Test func signingInAlsoMovesToAnotherAddress() async throws {
        let hub = StrictHub(time)
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        // The session is over, and the address that worked is gone.
        hub.state.withLock { ($0.tokens, $0.dead) = ([], ["https://10.0.0.1:1"]) }
        let time = time
        try await time.run(within: .seconds(50_000)) { try await time.sleep(.seconds(43_200)) }
        await #expect(throws: Never.self) {
            try await time.run(within: .seconds(50_000)) { _ = try await client.call(HubAPI.state()) }
        }
    }

    @Test func aHubWithEndlessNewsIsNotAskedWithoutAPause() async throws {
        let hub = StrictHub(time)
        hub.state.withLock { $0.newsEveryTime = true }
        let feed = HubFeed(client: try client(hub), pace: time.pace)
        let time = time
        try await time.run {
            await feed.start()
            try await time.sleep(.seconds(1))
            await feed.stop()
        }
        let polls = hub.state.withLock { $0.polls }
        #expect(polls <= 20)
    }

    /// The person pressed in the open app and put the phone away. iOS froze the
    /// app and wakes it an hour later: every timer is overdue, and they fire in
    /// the order in which they were due, the next attempt before the deadline.
    @Test func noAttemptStartsAfterTheDeadline() async throws {
        let sleepers = Mutex<[(due: Duration, resume: CheckedContinuation<Void, Never>)]>([])
        let now = Mutex(Duration.zero)
        let pace = Pace(
            elapsed: { now.withLock { $0 } },
            sleep: { duration in
                let due = now.withLock { $0 } + duration
                await withCheckedContinuation { resume in sleepers.withLock { $0.append((due, resume)) } }
                try Task.checkCancellation()
            },
            wallMs: { start }
        )
        let attempts = Mutex<[Duration]>([])
        let race = Task {
            await OriginRace(pace: pace).run(["a"], within: .seconds(15), rounds: .until(silence: .seconds(4))) { _ in
                attempts.withLock { $0.append(now.withLock { $0 }) }
                try await Task.sleep(for: .seconds(60))
            }
        }
        let wait = { (limit: Int, ready: () -> Bool) in
            for _ in 0..<limit where !ready() { try await Task.sleep(for: .milliseconds(1)) }
        }
        try await wait(20_000) { sleepers.withLock { $0.count } == 2 && attempts.withLock { $0.count } == 1 }
        now.withLock { $0 = .seconds(3_600) }
        let due = sleepers.withLock { sleepers in
            defer { sleepers = [] }
            return sleepers.sorted { $0.due < $1.due }
        }
        #expect(due.map(\.due) == [.seconds(4), .seconds(15)])
        for sleeper in due {
            sleeper.resume.resume()
            try await wait(1_000) { attempts.withLock { $0.count } == 2 }
        }
        _ = await race.value
        try await wait(1_000) { sleepers.withLock { !$0.isEmpty } }
        for sleeper in sleepers.withLock({ $0 }) { sleeper.resume.resume() }
        let started = attempts.withLock { $0 }
        #expect(started == [.zero])
    }
}
