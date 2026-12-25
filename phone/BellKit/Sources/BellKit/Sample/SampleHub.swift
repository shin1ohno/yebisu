#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
import Foundation
import Synchronization

/// A hub that exists only in this process. It speaks the phone-facing API with
/// fixed content, so the whole app runs in a UI test exactly as it does with a
/// real hub, and nothing ever reaches a network.
///
/// It decides like a host: an answer that does not fit its card is refused, the
/// first one counts, and a repeated request gets its first result. It checks no
/// signature.
public final class SampleHub: HubTransport {
    private struct State {
        var world: SampleWorld
        var rev: UInt64 = 1
        var decided: [RequestId: Outcome] = [:]
        var claims = 0
        var screenRev: UInt64 = 1
        var typed = ""
        /// Whether somebody has vouched for the new iPad.
        var endorsed = false
    }

    public let scene: SampleScene
    private let pace: Pace
    private let state: Mutex<State>
    /// As long as a good mobile connection takes.
    private static let delay: Duration = .milliseconds(40)

    public init(_ scene: SampleScene, pace: Pace = .system) throws {
        self.scene = scene
        self.pace = pace
        state = Mutex(State(world: try SampleWorld(scene, nowMs: pace.wallMs())))
    }

    /// A signer for the sample: keys of this process, and no question to the
    /// person, because no test can pass Face ID.
    public static func signer() -> any AnswerSigner { SampleSigner() }

    /// Puts into `stores` what the app would have from earlier days.
    public func prepare(_ stores: BellStores) throws {
        guard scene.isPaired else { return }
        let nowMs = pace.wallMs()
        let fingerprint = Fingerprint(certificate: Data("sample".utf8))
        try stores.hub.pair(PairedHub(
            hub: SampleWorld.hub, device: SampleWorld.device, fingerprint: fingerprint,
            addresses: AddressBook(["https://100.64.0.10:7444", "https://192.168.1.10:7444"]),
            keyCheck: "1F0C 77A2 9E3B 5D84"
        ))
        try stores.hub.save(ClockSample(sentMs: nowMs, hubMs: nowMs, roundTripMs: 40), for: SampleWorld.device)
        let day: UInt64 = 24 * 60 * 60 * 1_000
        let token = Data(repeating: 7, count: 32)
        try stores.hub.save(PushRegistration(
            tokens: PushTokens(environment: .development, alert: token, activityStart: token), registeredMs: nowMs - day / 8
        ), for: SampleWorld.device)
        try stores.questions.note(QuestionStore.LastPush(atMs: nowMs - 60_000, sentMs: nowMs - 61_200))
        guard scene == .offline else { return }
        // What was known before the network went away.
        var inbox = QuestionInbox()
        let number = inbox.ask()
        inbox.take(try BoundedJSON.decode(HubState.self, from: stateBody()), askedAt: number)
        try stores.questions.save(inbox)
    }

    public func send(_ request: HubRequest, to address: String) async throws -> HubReply {
        try await pace.sleep(Self.delay)
        guard scene != .offline else { throw TransportFailure.notConnected }
        let parts = request.path.split(separator: "?", maxSplits: 1)
        let path = parts.first.map(String.init) ?? ""
        let query = parts.count > 1 ? String(parts[1]) : ""
        switch (request.method, path) {
        case (.get, "/v1/ping"): return done(["hub": .text(SampleWorld.hub.hex)])
        case (.post, "/v1/session/challenge"):
            return done(["challenge": Self.secret(1), "nonce": Self.secret(2)])
        case (.post, "/v1/session"):
            return done(["token": Self.secret(3), "expires_ms": .number(pace.wallMs() + 43_200_000)])
        case (.post, "/v1/elevate"): return done(["until_ms": .number(pace.wallMs() + 300_000)])
        case (.put, "/v1/push"), (.post, "/v1/receipts"), (.delete, "/v1/devices/self"): return done()
        case (.get, "/v1/endorsements"): return done(["devices": .list(waiting())])
        case (.post, "/v1/endorse"):
            state.withLock { $0.endorsed = true }
            return done()
        case (.post, "/v1/pair/claim"): return try claim(request)
        case (.get, _) where path.hasPrefix("/v1/pair/claim/"): return claimState()
        case (.post, "/v1/answer"): return try answer(request)
        case (.get, "/v1/state"): return try await poll(query)
        case (.get, _) where path.hasSuffix("/changes"): return HubReply(status: 200, body: Data(SampleText.changes.utf8))
        case (.get, _) where path.hasPrefix("/v1/questions/"): return try question(String(path.dropFirst(14)))
        case (.get, _) where path.hasSuffix("/screen"): return try await screen(query)
        case (.post, _) where path.hasSuffix("/input"): return type(request)
        default: return refusal(404, "not_found")
        }
    }

    // MARK: Pairing

    private func claim(_ request: HubRequest) throws -> HubReply {
        struct Body: Decodable {
            let token: String
            let kind: DeviceKind
            let keys: [String: String]
            let seal: String
        }
        let body = try BoundedJSON.decode(Body.self, from: request.body ?? Data())
        let point = { (text: String?) in try P256.Signing.PublicKey(x963Representation: text.flatMap(Base64URL.decode) ?? Data()) }
        let keys = try DeviceKeys(
            name: "", kind: body.kind, everyday: point(body.keys["everyday"]),
            presence: body.keys["presence"].map { try point($0) },
            seal: P256.KeyAgreement.PublicKey(x963Representation: Base64URL.decode(body.seal) ?? Data())
        )
        let nonce = Data(repeating: 4, count: PairingCode.secret)
        let digits = PairingCode.digits(token: Base64URL.decode(body.token) ?? Data(), keys: keys, nonce: nonce)
        state.withLock { $0.claims = 0 }
        return done(["claim": Self.secret(5), "code": .text(digits), "nonce": .text(Base64URL.encode(nonce))])
    }

    /// Long enough for a test to see the digits, then the person at the host has
    /// agreed.
    private func claimState() -> HubReply {
        let claims = state.withLock { state in
            state.claims += 1
            return state.claims
        }
        guard claims > 3 else { return done(["state": "waiting"]) }
        return done([
            "state": "approved", "device": .text(SampleWorld.device.hex), "hub": .text(SampleWorld.hub.hex),
            "addresses": .list([]), "hosts": .list([.object(["host": .text(SampleWorld.hub.hex), "name": "pro-dev"])]),
        ])
    }

    /// The new iPad of the scene `devices`. Its keys are made from fixed bytes, so its
    /// digits are the same in every run.
    private func waiting() -> [JSONValue] {
        guard scene == .devices, !state.withLock({ $0.endorsed }) else { return [] }
        let point = { (byte: UInt8) -> JSONValue? in
            let key = try? P256.Signing.PrivateKey(rawRepresentation: Data(repeating: byte, count: 32))
            return key.map { .text(Base64URL.encode($0.publicKey.x963Representation)) }
        }
        guard let everyday = point(21), let presence = point(22), let seal = point(23) else { return [] }
        return [.object([
            "device": .text((SampleWorld.id("iPad") as DeviceId).hex), "name": "iPad", "kind": "tablet",
            "keys": .object(["everyday": everyday, "presence": presence]), "seal": seal,
            "paired_ms": .number(pace.wallMs() - 180_000), "hosts": .list(["mini", "air"]),
        ])]
    }

    // MARK: Questions

    private func answer(_ request: HubRequest) throws -> HubReply {
        let envelope = try AnswerEnvelope.decode(request.body ?? Data())
        let nowMs = pace.wallMs()
        let outcome = state.withLock { state -> Outcome in
            if let known = state.decided[envelope.request] { return known }
            let outcome = decide(envelope, state.world)
            state.decided[envelope.request] = outcome
            if outcome.endsQuestion != nil, let card = state.world.cards.first(where: { $0.question == envelope.question }) {
                state.world.end(card, outcome, request: envelope.request, nowMs: nowMs)
                state.rev += 1
            }
            return outcome
        }
        guard case var .object(body) = try JSONValue(outcome) else { return refusal(500, "internal") }
        body["request"] = .text(envelope.request.hex)
        body["question"] = .text(envelope.question.hex)
        return done(body)
    }

    private func decide(_ envelope: AnswerEnvelope, _ world: SampleWorld) -> Outcome {
        guard let card = world.cards.first(where: { $0.question == envelope.question }) else { return .closed(.answered) }
        if scene == .closed { return .closed(.answeredAtTerminal) }
        guard world.reaches(card) else { return .hostUnreachable }
        return switch envelope.misfit(for: card) {
        case nil: .applied
        case .changed: .changed
        case .notOffered: .notOffered
        case .needsMoreTrust: .needsMoreTrust
        }
    }

    private func poll(_ query: String) async throws -> HubReply {
        let since = Self.number("since", in: query)
        for _ in 0..<((Self.number("wait", in: query) ?? 0) * 4) {
            guard state.withLock({ $0.rev }) == since else { break }
            try await pace.sleep(.milliseconds(250))
        }
        return HubReply(status: 200, body: try stateBody())
    }

    private func stateBody() throws -> Data {
        struct Body: Encodable {
            let v = 1
            let rev: UInt64
            let now_ms: UInt64
            let cards: [Card]
            let hosts: [FleetHost]
            let recent: [RecentQuestion]
        }
        let (rev, world) = state.withLock { ($0.rev, $0.world) }
        return try BoundedJSON.encode(Body(
            rev: rev, now_ms: pace.wallMs(), cards: world.cards, hosts: world.hosts, recent: world.recent
        ))
    }

    private func question(_ hex: String) throws -> HubReply {
        struct Body: Encodable {
            let v = 1
            let card: Card
            let evidence: String
        }
        let world = state.withLock { $0.world }
        guard let card = world.cards.first(where: { $0.question.hex == hex }), let evidence = world.evidence[card.question]
        else { return refusal(404, "not_found") }
        return HubReply(status: 200, body: try BoundedJSON.encode(Body(card: card, evidence: evidence)))
    }

    // MARK: Terminal

    private func screen(_ query: String) async throws -> HubReply {
        let since = Self.number("since", in: query)
        for _ in 0..<((Self.number("wait", in: query) ?? 0) * 4) {
            guard state.withLock({ $0.screenRev }) == since else { break }
            try await pace.sleep(.milliseconds(250))
        }
        let (rev, typed) = state.withLock { ($0.screenRev, $0.typed) }
        return HubReply(status: 200, body: try SampleText.screen(rev: rev, typed: typed))
    }

    /// Shows what was typed behind the prompt, so a test can see that it arrived.
    private func type(_ request: HubRequest) -> HubReply {
        struct Body: Decodable {
            let keys: [String]?
            let text: String?
        }
        let body = request.body.flatMap { try? BoundedJSON.decode(Body.self, from: $0) }
        state.withLock { state in
            state.typed = String((state.typed + (body?.text ?? "") + (body?.keys ?? []).joined()).suffix(40))
            state.screenRev += 1
        }
        return done()
    }

    // MARK: Replies

    private static func secret(_ byte: UInt8) -> JSONValue { .text(Base64URL.encode(Data(repeating: byte, count: 32))) }

    private static func number(_ name: String, in query: String) -> UInt64? {
        for pair in query.split(separator: "&") where pair.hasPrefix("\(name)=") {
            return UInt64(pair.dropFirst(name.count + 1))
        }
        return nil
    }

    private func done(_ body: [String: JSONValue] = [:]) -> HubReply {
        var body = body
        body["v"] = .number(1)
        body["now_ms"] = .number(pace.wallMs())
        guard let data = try? BoundedJSON.encode(JSONValue.object(body)) else { return refusal(500, "internal") }
        return HubReply(status: 200, body: data)
    }

    private func refusal(_ status: Int, _ word: String) -> HubReply {
        HubReply(status: status, body: Data(#"{"v":1,"error":"\#(word)"}"#.utf8))
    }
}

/// Keys that live as long as the process.
private struct SampleSigner: AnswerSigner {
    let device = SampleWorld.device
    let hasPresenceKey = true
    private let key = P256.Signing.PrivateKey()

    func sign(_ message: Data, level: TrustLevel) async throws -> Data {
        try key.signature(for: message).rawRepresentation
    }
}
