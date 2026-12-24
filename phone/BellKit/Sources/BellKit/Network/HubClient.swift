import Foundation

/// This device at its hub: finds an address that works, keeps one session, and
/// makes the calls that need one. Answers do not go through it; `AnswerSender`
/// needs no session.
public actor HubClient {
    public enum Failure: Error, Hashable, Sendable {
        /// No address answered as this hub.
        case unreachable
        /// The hub does not know this device (any more).
        case notPaired
    }

    /// The race for an address must leave time for the call itself.
    static let reach: Duration = .seconds(6)
    /// Batches one upload sends at most.
    private static let maxBatches = 100
    /// A session is renewed before it ends.
    private static let margin: Duration = .seconds(60)

    /// A session belongs to the hub, not to an address, so it outlives a change
    /// of the network.
    private struct Entrance: Sendable {
        let token: String
        /// On the pace's clock.
        let until: Duration
    }

    public nonisolated let hub: HostId
    public nonisolated let device: DeviceId
    /// The address book after every change, to be saved.
    public nonisolated let books: AsyncStream<AddressBook>
    /// The newest comparison of this device's clock with the hub's.
    public private(set) var clock: ClockSample?

    private var book: AddressBook
    private let signer: any AnswerSigner
    private let transport: any HubTransport
    private let pace: Pace
    private let race: OriginRace
    private let saved: AsyncStream<AddressBook>.Continuation
    private var address: String?
    private var entrance: Entrance?
    /// One sign-in for all calls that wait for it.
    private var entering: Task<Entrance, any Error>?

    public init(_ paired: PairedHub, signer: any AnswerSigner, transport: any HubTransport, pace: Pace = .system) {
        hub = paired.hub
        device = paired.device
        book = paired.addresses
        self.signer = signer
        self.transport = transport
        self.pace = pace
        race = OriginRace(pace: pace)
        (books, saved) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(1))
    }

    deinit { saved.finish() }

    /// The addresses to send an answer to, best first.
    public var addresses: [String] { book.ordered }

    /// An answer got through at this address.
    public func answered(at address: String) {
        guard book.lastGood != address else { return }
        book.answered(address)
        saved.yield(book)
    }

    /// Looks for a working address again, because the network has changed.
    public func networkChanged() {
        address = nil
    }

    /// Makes one call within a session. A session that has ended is renewed once;
    /// a call that changes nothing is repeated once at another address.
    public func call<Value>(_ call: HubCall<Value>) async throws -> Value {
        var renewed = false
        var moved = false
        while true {
            let entrance = try await enter()
            let (address, _) = try await contact()
            var request = call.request
            request.bearer = entrance.token
            do {
                return try call.value(of: try await transport.sendAgainWhenCancelled(request, to: address))
            } catch let refusal as HubRefusal where refusal.isUnauthorized {
                if self.entrance?.token == entrance.token { self.entrance = nil }
                guard !renewed else { throw Failure.notPaired }
                renewed = true
            } catch let failure as TransportFailure where failure != .tooLarge {
                // The caller gave up; that says nothing about the address.
                try Task.checkCancellation()
                leave(address)
                guard call.request.method == .get, !moved else { throw failure }
                moved = true
            }
        }
    }

    /// Lets this session type into terminals for a few minutes. The system asks
    /// the person for Face ID, Touch ID or the code.
    public func elevate() async throws -> Elevation {
        try await prove(.elevate) { try HubAPI.elevate($0, signature: $1) }
    }

    /// Pairs the owner's watch, for which this phone vouches.
    public func enrol(_ watch: WatchKeys) async throws -> Welcome {
        try await prove(.watch(watch)) { try HubAPI.enrol(watch, $0, signature: $1) }
    }

    /// Sends all receipts, oldest first. Returns how many the hub has now, and
    /// how many it refused for good; those are gone from the journal too.
    public func upload(_ journal: ReceiptJournal) async throws -> (sent: Int, refused: Int) {
        var sent = 0
        var refused = 0
        var limit = ReceiptBatch.limit
        let signer = signer
        // Bounded, in case a file cannot be removed and comes back every time.
        for _ in 0..<Self.maxBatches {
            let (address, clock) = try await contact()
            let batch = try await journal.batch(
                hub: hub, device: device, clock: clock, nowMs: pace.wallMs(), limit: limit,
                sign: { try await signer.sign($0, level: .locked) }
            )
            guard let batch else { return (sent, refused) }
            let call = HubAPI.receipts(batch)
            do {
                _ = try call.value(of: try await transport.sendAgainWhenCancelled(call.request, to: address))
                sent += batch.count
                limit = min(limit * 2, ReceiptBatch.limit)
                journal.acknowledge(batch)
            } catch let refusal as HubRefusal where refusal.status == 400 || refusal.status == 413 {
                // One bad receipt must not hold back all others: look for it.
                if batch.count == 1 {
                    refused += 1
                    journal.acknowledge(batch)
                } else {
                    limit = batch.count / 2
                }
            } catch let failure as TransportFailure {
                leave(address)
                throw failure
            }
        }
        return (sent, refused)
    }

    /// An address where this hub answers now, with a fresh look at its clock.
    private func contact() async throws -> (String, ClockSample) {
        if let address, let clock { return (address, clock) }
        let (hub, pace, transport) = (hub, pace, transport)
        let ended = await race.run(book.ordered, within: Self.reach) { address in
            let (sentMs, start) = (pace.wallMs(), pace.elapsed())
            let pong = try HubAPI.ping.value(
                of: try await transport.sendAgainWhenCancelled(HubAPI.ping.request, to: address)
            )
            guard pong.hub == hub else { throw TransportFailure.wrongHub }
            return ClockSample(
                sentMs: sentMs, hubMs: pong.nowMs, roundTripMs: (pace.elapsed() - start).milliseconds
            )
        }
        guard case let .won(address, sample) = ended else { throw Failure.unreachable }
        self.address = address
        clock = sample
        answered(at: address)
        return (address, sample)
    }

    /// A session that is still good, or a new one.
    private func enter() async throws -> Entrance {
        if let entrance, pace.elapsed() < entrance.until { return entrance }
        if let entering { return try await entering.value }
        let task = Task { try await signIn() }
        entering = task
        defer { entering = nil }
        let entrance = try await task.value
        self.entrance = entrance
        return entrance
    }

    private func signIn() async throws -> Entrance {
        let (address, clock) = try await contact()
        do {
            let (challenge, signature) = try await proof(of: .signIn, at: address)
            let call = try HubAPI.signIn(challenge, signature: signature)
            let session = try call.value(of: try await transport.send(call.request, to: address))
            // By the hub's clock, so a wrong clock here ends no session.
            let nowMs = clock.hubMs(atDevice: pace.wallMs())
            let lasts = Duration.milliseconds(Int64(clamping: session.expiresMs > nowMs ? session.expiresMs - nowMs : 0))
            if !session.addresses.isEmpty {
                let before = book
                book.update(session.addresses, from: address)
                if book != before { saved.yield(book) }
            }
            return Entrance(token: session.token, until: pace.elapsed() + lasts - Self.margin)
        } catch let refusal as HubRefusal where refusal.isUnauthorized {
            throw Failure.notPaired
        } catch let failure as TransportFailure {
            leave(address)
            throw failure
        }
    }

    /// A challenge of the hub, signed for one purpose.
    private func proof(of purpose: SessionProof, at address: String) async throws -> (Challenge, Data) {
        let call = try HubAPI.challenge(for: device)
        let challenge = try call.value(of: try await transport.sendAgainWhenCancelled(call.request, to: address))
        let bytes = purpose.signedBytes(hub: hub, device: device, nonce: challenge.nonce)
        return (challenge, try await signer.sign(bytes, level: purpose.level))
    }

    /// A call that needs the session and a proof of presence.
    private func prove<Value>(
        _ purpose: SessionProof, _ make: (Challenge, Data) throws -> HubCall<Value>
    ) async throws -> Value {
        guard signer.hasPresenceKey else { throw SigningFailure.needsApp }
        let (address, _) = try await contact()
        let (challenge, signature) = try await proof(of: purpose, at: address)
        return try await call(try make(challenge, signature))
    }

    private func leave(_ used: String) {
        if address == used { address = nil }
    }
}
