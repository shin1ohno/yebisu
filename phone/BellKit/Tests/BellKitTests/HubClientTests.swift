import Foundation
import Synchronization
import Testing
@testable import BellKit

/// A hub that knows one device, for the calls that need a session.
private final class SessionHub: HubTransport {
    struct State {
        var dead: Set<String> = []
        var strangers: Set<String> = []
        var paired = true
        var tokens: Set<String> = []
        var signIns = 0
        var challenges = 0
        var calls: [String] = []
        var state = Sample.state([])
        var receipts: Set<String> = []
        var poison: PushId?
        var cancelsNext = 0
        var polls = 0
    }

    let time: VirtualTime
    let state = Mutex(State())

    init(_ time: VirtualTime) { self.time = time }

    func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        try await time.sleep(.milliseconds(5))
        let path = String(request.path.split(separator: "?")[0])
        let (dead, stranger, cancelled) = state.withLock { state in
            state.calls.append(path)
            defer { state.cancelsNext = max(0, state.cancelsNext - 1) }
            return (state.dead.contains(address), state.strangers.contains(address), state.cancelsNext > 0)
        }
        if cancelled { throw TransportFailure.cancelledBySystem }
        if dead {
            try await time.sleep(.seconds(1))
            throw TransportFailure.interrupted
        }
        switch path {
        case "/v1/ping":
            let hub: HostId = stranger ? byte(0x99) : Sample.host
            return try reply(["hub": hub.hex, "now_ms": start + 2_000])
        case "/v1/session/challenge":
            state.withLock { $0.challenges += 1 }
            return try reply([
                "challenge": Base64URL.encode(Data(repeating: 1, count: 16)),
                "nonce": Base64URL.encode(Data(repeating: 2, count: 32)), "expires_ms": start + 60_000,
            ])
        case "/v1/session":
            let token = state.withLock { state -> String? in
                guard state.paired else { return nil }
                state.signIns += 1
                let token = Base64URL.encode(Data(repeating: UInt8(state.signIns), count: 32))
                state.tokens.insert(token)
                return token
            }
            guard let token else { return refusal(401, "unauthorized") }
            return try reply(["token": token, "expires_ms": start + 2_000 + 43_200_000, "addresses": ["https://10.0.0.1:1", "https://10.0.0.2:1"]])
        case "/v1/receipts":
            let body = try Vectors.object(#require(request.body))
            let list = try JSONDecoder().decode([Receipt].self, from: body.json("receipts"))
            let refused = state.withLock { state in
                if let poison = state.poison, list.contains(where: { $0.push == poison }) { return true }
                state.receipts.formUnion(list.map { "\($0.push.hex)\($0.event)" })
                return false
            }
            return refused ? refusal(400, "malformed") : try reply(["accepted": list.count, "now_ms": start])
        default:
            guard let bearer = request.bearer, state.withLock({ $0.tokens.contains(bearer) }) else {
                return refusal(401, "unauthorized")
            }
            return try await answer(path, request)
        }
    }

    private func answer(_ path: String, _ request: HubRequest) async throws -> HubReply {
        switch path {
        case "/v1/elevate":
            return try reply(["until_ms": start + 300_000, "now_ms": start])
        case "/v1/state":
            let since = request.path.range(of: "since=").flatMap { UInt64(request.path[$0.upperBound...].prefix { $0.isNumber }) }
            let wait = request.path.range(of: "wait=").flatMap { Int(request.path[$0.upperBound...]) } ?? 0
            state.withLock { $0.polls += 1 }
            for _ in 0..<(wait * 10) {
                if state.withLock({ $0.state.rev }) != since { break }
                try await time.sleep(.milliseconds(100))
            }
            let now = state.withLock { $0.state }
            let cards = try now.cards.map { try JSONSerialization.jsonObject(with: BoundedJSON.encode($0)) }
            let hosts = try now.hosts.map { try JSONSerialization.jsonObject(with: BoundedJSON.encode($0)) }
            return try reply(["rev": now.rev, "now_ms": now.nowMs, "cards": cards, "hosts": hosts, "recent": [[String: Any]]()])
        default:
            return refusal(404, "not_found")
        }
    }

    private func reply(_ body: [String: Any]) throws -> HubReply {
        HubReply(status: 200, body: try JSONSerialization.data(withJSONObject: body.merging(["v": 1]) { $1 }))
    }

    private func refusal(_ status: Int, _ word: String) -> HubReply {
        HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8))
    }
}

struct HubClientTests {
    private let time = VirtualTime()
    private let addresses = ["https://10.0.0.1:1", "https://10.0.0.2:1"]

    private func paired() throws -> PairedHub {
        PairedHub(
            hub: Sample.host, device: Sample.device, fingerprint: try #require(Fingerprint(String(repeating: "ab", count: 32))),
            addresses: AddressBook(addresses)
        )
    }

    private func client(_ hub: SessionHub) throws -> HubClient {
        HubClient(try paired(), signer: SoftwareSigner(), transport: hub, pace: time.pace)
    }

    @Test func manyCallsShareOneSession() async throws {
        let hub = SessionHub(time)
        let client = try client(hub)
        try await time.run {
            try await withThrowingTaskGroup(of: Void.self) { group in
                for _ in 0..<8 { group.addTask { _ = try await client.call(HubAPI.state()) } }
                try await group.waitForAll()
            }
        }
        hub.state.withLock { #expect($0.signIns == 1 && $0.polls == 8) }
        let clock = await client.clock
        #expect(clock?.hubMs == start + 2_000)
    }

    @Test func aSessionThatEndedIsRenewedOnce() async throws {
        let hub = SessionHub(time)
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        hub.state.withLock { $0.tokens = [] }
        try await time.run { _ = try await client.call(HubAPI.state()) }
        hub.state.withLock { #expect($0.signIns == 2) }
        // Unpaired: the hub gives a challenge to everybody, and then refuses.
        hub.state.withLock { ($0.tokens, $0.paired) = ([], false) }
        await #expect(throws: HubClient.Failure.notPaired) {
            try await time.run { _ = try await client.call(HubAPI.state()) }
        }
    }

    @Test func aCallMovesToAnotherAddress() async throws {
        let hub = SessionHub(time)
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        hub.state.withLock { $0.dead = ["https://10.0.0.1:1"] }
        try await time.run { _ = try await client.call(HubAPI.state()) }
        // The session belongs to the hub and goes along.
        #expect(hub.state.withLock { $0.signIns } == 1)
        #expect(await client.addresses.first == "https://10.0.0.2:1")
        var books = client.books.makeAsyncIterator()
        #expect(await books.next()?.lastGood == "https://10.0.0.2:1")
        hub.state.withLock { $0.dead = ["https://10.0.0.1:1", "https://10.0.0.2:1"] }
        await #expect(throws: (any Error).self) { try await time.run { _ = try await client.call(HubAPI.state()) } }
        // Another hub at a known address is not this hub.
        hub.state.withLock { ($0.dead, $0.strangers) = ([], ["https://10.0.0.1:1", "https://10.0.0.2:1"]) }
        await client.networkChanged()
        await #expect(throws: HubClient.Failure.unreachable) {
            try await time.run { _ = try await client.call(HubAPI.state()) }
        }
    }

    @Test func aRequestThatIOSCancelledIsRepeated() async throws {
        let hub = SessionHub(time)
        hub.state.withLock { $0.cancelsNext = 2 }
        let client = try client(hub)
        try await time.run { _ = try await client.call(HubAPI.state()) }
        #expect(hub.state.withLock { $0.polls } == 1)
    }

    @Test func aCallTheAppGaveUpLeavesTheAddressAlone() async throws {
        let hub = SessionHub(time)
        let client = try client(hub)
        let time = time
        try await time.run {
            _ = try await client.call(HubAPI.state())
            let rev = hub.state.withLock { $0.state.rev }
            let poll = Task { try await client.call(HubAPI.state(since: rev, wait: .seconds(25))) }
            try await time.sleep(.seconds(1))
            poll.cancel()
            await #expect(throws: CancellationError.self) { try await poll.value }
            _ = try await client.call(HubAPI.state())
        }
        #expect(hub.state.withLock { state in state.calls.count { $0 == "/v1/ping" } } == 1)
    }

    @Test func typingNeedsAProofOfPresence() async throws {
        let hub = SessionHub(time)
        let client = try client(hub)
        #expect(try await time.run { try await client.elevate() }.lasts == .seconds(300))
        let watch = HubClient(try paired(), signer: SoftwareSigner(presence: nil), transport: hub, pace: time.pace)
        await #expect(throws: SigningFailure.needsApp) { try await time.run { try await watch.elevate() } }
    }

    @Test func aBadReceiptHoldsBackNoOther() async throws {
        let scratch = Scratch()
        let journal = try ReceiptJournal(folder: scratch.url)
        for index in 1...20 {
            try journal.note(.shown, push: byte(UInt8(index)), question: byte(1), surface: .app, at: start + UInt64(index))
        }
        let hub = SessionHub(time)
        hub.state.withLock { $0.poison = byte(13) }
        let client = try client(hub)
        let result = try await time.run { try await client.upload(journal) }
        #expect(result == (19, 1) && journal.waiting == 0)
        #expect(hub.state.withLock { $0.receipts.count } == 19)
        // It is not gone, and goes out when the hub has learnt to read it.
        #expect(journal.refused == 1)
        hub.state.withLock { $0.poison = nil }
        journal.offerRefusedAgain()
        #expect(try await time.run { try await client.upload(journal) } == (1, 0))
        #expect(journal.waiting == 0 && journal.refused == 0 && hub.state.withLock { $0.receipts.count } == 20)
        // Without a network they stay.
        try journal.note(.shown, push: byte(30), question: nil, surface: .app, at: start)
        hub.state.withLock { $0.dead = Set(addresses) }
        await #expect(throws: (any Error).self) { try await time.run { try await client.upload(journal) } }
        #expect(journal.waiting == 1)
    }

    @Test func theFeedFollowsTheHub() async throws {
        let hub = SessionHub(time)
        let feed = HubFeed(client: try client(hub), pace: time.pace)
        let time = time
        let card = try Sample.card(1)
        try await time.run {
            await feed.start()
            try await time.sleep(.seconds(5))
            hub.state.withLock { $0.state = Sample.state([card], rev: 2) }
            try await time.sleep(.seconds(1))
            #expect(await feed.item(card.question)?.standing == .open)
            // Everything dies, and comes back after a while.
            hub.state.withLock { $0.dead = ["https://10.0.0.1:1", "https://10.0.0.2:1"] }
            hub.state.withLock { $0.state = Sample.state([], rev: 3) }
            try await time.sleep(.seconds(90))
            hub.state.withLock { $0.dead = [] }
            await feed.refresh(networkChanged: true)
            try await time.sleep(.seconds(5))
            #expect(await feed.item(card.question)?.standing == .ended(.withdrawn))
            await feed.stop()
        }
        var snapshots = feed.snapshots.makeAsyncIterator()
        let last = await snapshots.next()
        #expect(last?.status == .online && last?.inbox.rev == 3)
        // One poll is held for long; a quiet hub is not asked again and again.
        #expect(hub.state.withLock { $0.polls } < 20)
    }

    @Test func theFeedStopsWhenTheDeviceIsUnpaired() async throws {
        let hub = SessionHub(time)
        hub.state.withLock { $0.paired = false }
        let feed = HubFeed(client: try client(hub), pace: time.pace)
        let time = time
        try await time.run {
            await feed.start()
            try await time.sleep(.seconds(60))
        }
        var snapshots = feed.snapshots.makeAsyncIterator()
        #expect(await snapshots.next()?.status == .notPaired)
        // Asked twice, in case the hub had restarted in between, and no more.
        #expect(hub.state.withLock { $0.challenges } == 2)
        hub.state.withLock { $0.paired = true }
        try await time.run {
            await feed.start()
            try await time.sleep(.seconds(5))
            await feed.stop()
        }
        #expect(await snapshots.next()?.status == .online)
    }

    @Test func pausesGrowToHalfAMinute() {
        #expect(HubFeed.pause(after: 0) == .seconds(1))
        #expect(HubFeed.pause(after: 2) == .milliseconds(2_250))
        #expect(HubFeed.pause(after: 1_000) == .seconds(30))
    }
}
