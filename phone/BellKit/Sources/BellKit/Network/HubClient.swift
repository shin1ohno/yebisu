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
        /// The hub knows this device and refused its proof of presence, twice. It
        /// waits for a proof for a minute, so the person probably took longer.
        case proofRefused
    }

    /// The race for an address must leave time for the call itself.
    static let reach: Duration = .seconds(6)
    /// Batches one upload sends at most.
    private static let maxBatches = 100
    /// So many single receipts refused, and none taken, are the hub's fault.
    private static let maxDoubtful = 16
    /// An answer to a challenge within this time was certainly not too late: the
    /// hub forgets a challenge after a minute.
    private static let inTime: Duration = .seconds(45)
    /// A greater change of the wall clock was not the network's fine tuning.
    private static let maxStepMs = 100.0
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
    /// `Self.lead` when that was measured.
    private var clockLead = 0.0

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

    /// Makes one call within a session. A session that has ended is renewed once.
    /// When the address fails, the call goes on at another one, once; but a call
    /// that changes something is not sent twice.
    public func call<Value>(_ call: HubCall<Value>) async throws -> Value {
        var renewed = false
        var moved = false
        while true {
            var used: String?
            do {
                let entrance = try await enter()
                let (address, _) = try await contact()
                used = address
                var request = call.request
                request.bearer = entrance.token
                do {
                    return try call.value(of: try await transport.sendAgainWhenCancelled(request, to: address, pace: pace))
                } catch let refusal as HubRefusal where refusal.isUnauthorized {
                    // In a session that has just begun it is the call that was
                    // refused. Whether the device is paired, `signIn` finds out.
                    guard !renewed else { throw refusal }
                    if self.entrance?.token == entrance.token { self.entrance = nil }
                    renewed = true
                }
            } catch let failure as TransportFailure where failure != .tooLarge {
                // The caller gave up; that says nothing about the address.
                try Task.checkCancellation()
                if let used { leave(used) }
                guard !moved, used == nil || call.request.method == .get else { throw failure }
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
    /// how many it refused although it took others; the journal keeps those apart.
    ///
    /// A hub that takes none at all has a fault of its own, for example another
    /// version. Then its refusal is thrown and every receipt stays.
    public func upload(_ journal: ReceiptJournal) async throws -> (sent: Int, refused: Int) {
        guard journal.waiting > 0 else { return (0, 0) }
        // The hub dates every receipt by this comparison of the clocks.
        _ = try await contact(fresh: true)
        var sent = 0
        var limit = ReceiptBatch.limit
        var doubtful: [ReceiptBatch] = []
        var refusal: HubRefusal?
        let signer = signer
        // Bounded, in case a file cannot be removed and comes back every time.
        for _ in 0..<Self.maxBatches {
            let (address, clock) = try await contact()
            let batch = try await journal.batch(
                hub: hub, device: device, clock: clock, nowMs: pace.wallMs(), limit: limit, skipping: doubtful,
                sign: { try await signer.sign($0, level: .locked) }
            )
            guard let batch else { break }
            let call = HubAPI.receipts(batch)
            do {
                _ = try call.value(of: try await transport.sendAgainWhenCancelled(call.request, to: address, pace: pace))
                sent += batch.count
                limit = min(limit * 2, ReceiptBatch.limit)
                journal.acknowledge(batch)
            } catch let refused as HubRefusal where refused.status == 400 || refused.status == 413 {
                refusal = refused
                // One bad receipt must not hold back all others: look for it.
                guard batch.count == 1 else {
                    limit = batch.count / 2
                    continue
                }
                doubtful.append(batch)
                guard sent > 0 || doubtful.count < Self.maxDoubtful else { throw refused }
            } catch let failure as TransportFailure {
                leave(address)
                throw failure
            }
        }
        if let refusal, sent == 0 { throw refusal }
        for batch in doubtful { journal.putAside(batch) }
        return (sent, doubtful.count)
    }

    /// How far the wall clock is ahead of the one that nobody sets. It changes
    /// only when somebody sets the wall clock.
    private static func lead(_ pace: Pace) -> Double {
        Double(pace.wallMs()) - Double(pace.elapsed().milliseconds)
    }

    /// An address where this hub answers, and a comparison with its clock. Both
    /// are kept until the address fails or this device's clock is set, unless a
    /// `fresh` look is needed: nobody here can see that the hub's clock was set.
    private func contact(fresh: Bool = false) async throws -> (String, ClockSample) {
        if !fresh, let address, let clock, abs(Self.lead(pace) - clockLead) <= Self.maxStepMs { return (address, clock) }
        let (hub, pace, transport) = (hub, pace, transport)
        let ended = await race.run(book.ordered, within: Self.reach) { address in
            let (sentMs, start, lead) = (pace.wallMs(), pace.elapsed(), Self.lead(pace))
            let pong = try HubAPI.ping.value(
                of: try await transport.sendAgainWhenCancelled(HubAPI.ping.request, to: address, pace: pace)
            )
            guard pong.hub == hub else { throw TransportFailure.wrongHub }
            let roundTrip = pace.elapsed() - start
            // The device slept meanwhile, so this says nothing about the clocks.
            guard roundTrip <= Self.reach else { throw TransportFailure.interrupted }
            return (ClockSample(sentMs: sentMs, hubMs: pong.nowMs, roundTripMs: roundTrip.milliseconds), lead)
        }
        guard case let .won(address, (sample, lead)) = ended else { throw Failure.unreachable }
        self.address = address
        (clock, clockLead) = (sample, lead)
        answered(at: address)
        return (address, sample)
    }

    /// A session that is still good, or a new one.
    private func enter() async throws -> Entrance {
        if let entrance, pace.elapsed() < entrance.until { return entrance }
        if let entering { return try await entering.value }
        let task = Task {
            // Before anybody who waits here goes on, so that after a failure the
            // next call signs in anew.
            defer { entering = nil }
            let entrance = try await signIn()
            self.entrance = entrance
            return entrance
        }
        entering = task
        return try await task.value
    }

    /// Starts a session. A refusal means that the hub does not know this device
    /// only when the answer came in time, because iOS may suspend the app between
    /// the challenge and the answer. It must come twice, because the hub may have
    /// restarted in between, and then it does not know its own challenge.
    private func signIn() async throws -> Entrance {
        let (address, clock) = try await contact()
        var refusals = 0
        for _ in 0..<4 {
            let begun = pace.elapsed()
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
                if pace.elapsed() - begun < Self.inTime { refusals += 1 }
                if refusals == 2 { throw Failure.notPaired }
            } catch let failure as TransportFailure {
                leave(address)
                throw failure
            }
        }
        // Interrupted every time. That says nothing about the pairing.
        throw Failure.unreachable
    }

    /// A challenge of the hub, signed for one purpose.
    private func proof(of purpose: SessionProof, at address: String) async throws -> (Challenge, Data) {
        let call = try HubAPI.challenge(for: device)
        let challenge = try call.value(of: try await transport.sendAgainWhenCancelled(call.request, to: address, pace: pace))
        let bytes = purpose.signedBytes(hub: hub, device: device, nonce: challenge.nonce)
        return (challenge, try await signer.sign(bytes, level: purpose.level))
    }

    /// A call that needs the session and a proof of presence. A refused proof is
    /// made once more, because the person may have left the first prompt open for
    /// longer than the hub waits.
    private func prove<Value>(
        _ purpose: SessionProof, _ make: (Challenge, Data) throws -> HubCall<Value>
    ) async throws -> Value {
        guard signer.hasPresenceKey else { throw SigningFailure.needsApp }
        for _ in 0..<2 {
            let (address, _) = try await contact()
            let (challenge, signature) = try await proof(of: purpose, at: address)
            do {
                return try await call(try make(challenge, signature))
            } catch let refusal as HubRefusal where refusal.isUnauthorized {
                continue
            }
        }
        throw Failure.proofRefused
    }

    private func leave(_ used: String) {
        if address == used { address = nil }
    }
}
