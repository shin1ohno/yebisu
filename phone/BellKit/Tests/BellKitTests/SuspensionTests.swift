import Foundation
import Synchronization
import Testing
@testable import BellKit

/// iOS may freeze the app at any moment and wake it an hour later. A person who
/// pressed something then has long given up, and whatever starts now is too late.
struct SuspensionTests {
    private let time = VirtualTime()

    /// Freezes the device while the first request is on its way.
    private final class Freezing: HubTransport {
        private let hub: any HubTransport
        private let time: VirtualTime
        private let path: String
        /// What iOS does to the request that was on its way; `nil` when its reply
        /// is there after all.
        private let failure: TransportFailure?
        private let awake = Mutex(true)

        init(_ hub: any HubTransport, _ time: VirtualTime, path: String, failure: TransportFailure?) {
            self.hub = hub
            self.time = time
            self.path = path
            self.failure = failure
        }

        func send(_ request: HubRequest, to address: String) async throws -> HubReply {
            let freezes = request.path.hasPrefix(path) && awake.withLock { awake in
                defer { awake = false }
                return awake
            }
            guard freezes else { return try await hub.send(request, to: address) }
            guard let failure else {
                let reply = try await hub.send(request, to: address)
                time.freeze(for: .seconds(3_600))
                return reply
            }
            time.freeze(for: .seconds(3_600))
            throw failure
        }
    }

    private func client(_ hub: any HubTransport, _ signer: any AnswerSigner = SoftwareSigner()) throws -> HubClient {
        let paired = PairedHub(
            hub: Sample.host, device: Sample.device, fingerprint: try #require(Fingerprint(String(repeating: "ab", count: 32))),
            addresses: AddressBook(["https://10.0.0.1:1", "https://10.0.0.2:1"])
        )
        return HubClient(paired, signer: signer, transport: hub, pace: time.pace)
    }

    @Test(arguments: [TransportFailure.cancelledBySystem, .interrupted, .notConnected])
    func anAnswerIsNotSentAnHourLate(failure: TransportFailure) async throws {
        let hub = FakeHub(time, ["a": [.works(.milliseconds(20))], "b": [.works(.milliseconds(20))]])
        let card = try Sample.card()
        let sender = AnswerSender(transport: Freezing(hub, time, path: "/v1/answer", failure: failure), pace: time.pace)
        let sent = try await time.run {
            await sender.answer(
                try #require(card.answer(picking: "c2")), for: card, on: .app, gate: .unlockedDevice,
                signing: AnswerSigning(signer: SoftwareSigner()), to: ["a", "b"]
            )
        }
        #expect(hub.state.withLock { $0.attempts.isEmpty && $0.applied.isEmpty })
        #expect(sent.report.end == (failure == .notConnected ? .notSent : .undecided))
    }

    @Test func keysAreNotTypedAnHourLate() async throws {
        let hub = StrictHub(time)
        let client = try client(Freezing(hub, time, path: "/v1/agents/", failure: .cancelledBySystem))
        let call = try HubAPI.input(.keys(["enter"]), to: "w1", on: Sample.host, request: byte(3))
        await #expect(throws: TransportFailure.cancelledBySystem) { try await time.run { try await client.call(call) } }
        #expect(hub.state.withLock { $0.typed.isEmpty })
        // Reading is as good as ever.
        let reading = try self.client(Freezing(hub, time, path: "/v1/state", failure: .cancelledBySystem))
        #expect(try await time.run { try await reading.call(HubAPI.state()) }.rev == 1)
    }

    /// The person leaves the prompt open again and again. The device is paired.
    @Test func aProofThatIsAlwaysLateIsNoLostPairing() async throws {
        let hub = StrictHub(time)
        let client = try client(hub, SlowSigner(time: time, slow: .presence, times: 2))
        await #expect(throws: HubClient.Failure.proofRefused) { try await time.run { try await client.elevate() } }
        #expect(try await time.run { try await client.elevate() }.lasts == .seconds(300))
        // A refusal may also mean that the session is over, so each cost one look.
        #expect(hub.state.withLock { $0.signIns } == 3)
    }

    @Test(arguments: [2, 3, 6]) func aSignInThatIsInterruptedAgainAndAgainIsNoLostPairing(times: Int) async throws {
        let hub = StrictHub(time)
        let feed = HubFeed(client: try client(hub, SlowSigner(time: time, slow: .locked, times: times)), pace: time.pace)
        let last = try await time.run { () -> HubFeed.Status? in
            await feed.start()
            let last = await feed.snapshots.first { $0.status == .online || $0.status == .notPaired }
            await feed.stop()
            return last?.status
        }
        #expect(last == .online)
    }

    /// Many screens wait for one sign-in, and its address is gone.
    @Test func everybodyWhoWaitsForASignInMovesAlong() async throws {
        let hub = StrictHub(time)
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        hub.state.withLock { ($0.tokens, $0.dead) = ([], ["https://10.0.0.1:1"]) }
        time.freeze(for: .seconds(43_200))
        try await time.run {
            try await withThrowingTaskGroup(of: Void.self) { group in
                for _ in 0..<8 { group.addTask { _ = try await client.call(HubAPI.state()) } }
                try await group.waitForAll()
            }
        }
        #expect(hub.state.withLock { $0.signIns } == 2)
        #expect(await client.addresses.first == "https://10.0.0.2:1")
    }

    /// A round trip of an hour says nothing about the clocks.
    @Test func theClocksAreNotComparedAcrossASleep() async throws {
        let client = try client(Freezing(StrictHub(time), time, path: "/v1/ping", failure: nil))
        await #expect(throws: HubClient.Failure.unreachable) { try await time.run { try await client.call(HubAPI.state()) } }
        #expect(await client.clock == nil)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        #expect(await client.clock.map { $0.errorMs < 100 } == true)
    }

    /// Nobody on this device can see that the hub's clock was put right.
    @Test func everyUploadComparesTheClocksAnew() async throws {
        let scratch = Scratch()
        let hub = StrictHub(time)
        let client = try client(hub)
        let journal = try ReceiptJournal(folder: scratch.url)
        for (index, aheadMs) in ([0, 30_000, 5_000] as [UInt64]).enumerated() {
            hub.state.withLock { $0.aheadMs = aheadMs }
            try journal.note(.shown, push: byte(UInt8(index)), question: byte(1), surface: .app, at: time.pace.wallMs())
            #expect(try await time.run { try await client.upload(journal) } == (1, 0))
            let batch = try Vectors.object(try #require(hub.state.withLock { $0.batches.last }))
            let clock = try JSONDecoder().decode(ClockSample.self, from: batch.json("clock"))
            #expect(abs(clock.offsetMs - Int64(aheadMs)) <= Int64(clock.errorMs) + 1)
        }
        // Nothing to send, nothing asked.
        let calls = hub.state.withLock { $0.pings }
        #expect(try await time.run { try await client.upload(journal) } == (0, 0))
        #expect(hub.state.withLock { $0.pings } == calls)
    }

    /// An older hub refuses every receipt of a kind it does not know.
    @Test(arguments: [0, 3, 15]) func aHubThatRefusesSomeReceiptsGetsTheOthers(bad: Int) async throws {
        let scratch = Scratch()
        let hub = StrictHub(time)
        hub.state.withLock { $0.unknownEvent = .cleared }
        let journal = try ReceiptJournal(folder: scratch.url)
        for index in 0..<30 {
            try journal.note(
                index < bad ? .cleared : .shown, push: byte(UInt8(index)), question: byte(1), surface: .notice, at: start + UInt64(index)
            )
        }
        let client = try client(hub)
        #expect(try await time.run { try await client.upload(journal) } == (30 - bad, bad))
        #expect(journal.waiting == 0 && journal.refused == bad)
        // One that takes nothing at all proves nothing about a single receipt.
        try journal.note(.cleared, push: byte(99), question: byte(1), surface: .notice, at: start)
        await #expect(throws: HubRefusal.self) { try await time.run { try await client.upload(journal) } }
        #expect(journal.waiting == 1 && journal.refused == bad)
    }
}
