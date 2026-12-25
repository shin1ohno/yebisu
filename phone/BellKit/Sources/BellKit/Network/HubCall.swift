import Foundation

/// One call of the phone-facing API: what to send and how to read the reply.
/// Building and reading need no network, so both are tested without one.
public struct HubCall<Value: Sendable>: Sendable {
    public var request: HubRequest
    let read: @Sendable (Data) throws -> Value
    /// The value of a refusal that says that the hub already did this.
    let repeated: Value?

    init(_ request: HubRequest, repeated: Value? = nil, read: @escaping @Sendable (Data) throws -> Value) {
        self.request = request
        self.read = read
        self.repeated = repeated
    }

    /// The value of a reply; throws `HubRefusal` for every status but 200.
    public func value(of reply: HubReply) throws -> Value {
        guard reply.status == 200 else {
            let refusal = HubRefusal(reply)
            if refusal.isRepeated, let repeated { return repeated }
            throw refusal
        }
        guard reply.body.count <= request.maxReply else { throw BellError.size("reply") }
        return try read(reply.body)
    }
}

extension HubCall where Value: Decodable {
    init(_ request: HubRequest) {
        let limit = request.maxReply
        self.init(request) { try BoundedJSON.decode(Value.self, from: $0, limit: limit) }
    }
}

/// `GET /v1/ping`: who answers here, and what time it is there.
public struct Pong: Decodable, Hashable, Sendable {
    public let hub: HostId
    public let nowMs: UInt64

    private enum CodingKeys: String, CodingKey {
        case hub
        case nowMs = "now_ms"
    }
}

/// A reply that only says that something was done, and when.
public struct Done: Decodable, Hashable, Sendable {
    public let nowMs: UInt64

    private enum CodingKeys: String, CodingKey { case nowMs = "now_ms" }
}

/// What became of keys or text for a terminal.
public enum Typed: Hashable, Sendable {
    case typed
    /// The hub had this request before, and its first reply was lost. It takes a
    /// request once, before it types, so this was typed once or not at all. The
    /// screen shows which; sending it again as a new request could type it twice.
    case probablyTyped
}

/// Apple's tokens of this device. Each registration replaces the last one.
public struct PushTokens: Codable, Hashable, Sendable {
    /// As in the `aps-environment` entitlement. The wrong one makes Apple refuse
    /// every push.
    public enum Environment: String, Codable, Sendable { case development, production }

    public var environment: Environment
    public var alert: String?
    /// Starts the Live Activity while the app is closed.
    public var activityStart: String?
    /// Updates the Live Activity that runs.
    public var activity: String?

    private enum CodingKeys: String, CodingKey {
        case environment, alert, activity
        case activityStart = "activity_start"
    }

    public init(environment: Environment, alert: Data? = nil, activityStart: Data? = nil, activity: Data? = nil) {
        self.environment = environment
        self.alert = alert.map { Hex.encode($0) }
        self.activityStart = activityStart.map { Hex.encode($0) }
        self.activity = activity.map { Hex.encode($0) }
    }
}

/// The complete text behind an open question.
struct EvidenceReply: Decodable, Sendable {
    let card: Card
    let evidence: String
}

/// The calls, by the paths of docs/bell-contract.md, "Phone-facing API".
public enum HubAPI {
    /// The longest a poll is held by the hub.
    public static let longestWait: Duration = .seconds(25)
    /// JSON may write a line feed or a quote as two bytes.
    static let maxEvidenceReply = 2 * 512 * 1024 + BoundedJSON.body
    static let maxScreen = 512 * 1024

    public static let ping = HubCall<Pong>(HubRequest(.get, "/v1/ping", timeout: .seconds(4)))

    /// Returns at once when the hub knows another revision than `since`,
    /// otherwise with the next change or after `wait`.
    public static func state(since: UInt64? = nil, wait: Duration = .zero) -> HubCall<HubState> {
        poll("/v1/state", since: since, wait: wait, query: [], maxReply: BoundedJSON.body)
    }

    /// The evidence of a card. It counts only when it is what that card's hash
    /// covers, and when the hub still shows the same card.
    public static func evidence(for card: Card) -> HubCall<Evidence> {
        let request = HubRequest(.get, "/v1/questions/\(card.question.hex)", maxReply: maxEvidenceReply)
        return HubCall(request) { body in
            let reply = try BoundedJSON.decode(EvidenceReply.self, from: body, limit: maxEvidenceReply)
            guard reply.card.digest == card.digest else { throw BellError.digest }
            return try Evidence(reply.evidence, for: card)
        }
    }

    /// The card of a question whose push had room only for a brief.
    public static func card(_ question: QuestionId) -> HubCall<Card> {
        let request = HubRequest(.get, "/v1/questions/\(question.hex)", maxReply: maxEvidenceReply)
        return HubCall(request) { body in
            let card = try BoundedJSON.decode(EvidenceReply.self, from: body, limit: maxEvidenceReply).card
            guard card.question == question else { throw BellError.shape("card") }
            return card
        }
    }

    public static func changes(_ question: QuestionId) -> HubCall<ChangeList> {
        HubCall(HubRequest(.get, "/v1/questions/\(question.hex)/changes", timeout: .seconds(15)))
    }

    public static func screen(
        of agent: Agent.ID, on host: HostId, since: UInt64? = nil, wait: Duration = .zero
    ) -> HubCall<TermScreen> {
        poll(
            "/v1/agents/\(segment(agent))/screen", since: since, wait: wait, query: ["host=\(host.hex)"],
            maxReply: maxScreen
        )
    }

    /// Types into a terminal. This is not an answer: the keys reach whatever has
    /// the focus there. `request` keeps a repeated call from typing twice, so it
    /// is new for every press and the same for its repeats.
    public static func input(
        _ input: TermInput.Send, to agent: Agent.ID, on host: HostId, request: RequestId
    ) throws -> HubCall<Typed> {
        struct Body: Encodable {
            var keys: [String]?
            var text: String?
            let request: RequestId
        }
        let body = switch input {
        case let .keys(keys): Body(keys: keys, request: request)
        case let .paste(text): Body(text: text, request: request)
        }
        let request = HubRequest(
            .post, "/v1/agents/\(segment(agent))/input?host=\(host.hex)", body: try BoundedJSON.encode(body)
        )
        return HubCall(request, repeated: .probablyTyped) { _ in .typed }
    }

    public static func register(_ tokens: PushTokens) throws -> HubCall<Done> {
        HubCall(HubRequest(.put, "/v1/push", body: try BoundedJSON.encode(tokens)))
    }

    public static let unpair = HubCall<Done>(HubRequest(.delete, "/v1/devices/self"))

    /// An envelope that is already signed. It needs no session.
    public static func answer(_ envelope: AnswerEnvelope) throws -> HubCall<Decision> {
        let (request, question) = (envelope.request, envelope.question)
        return HubCall(HubRequest(.post, "/v1/answer", body: try envelope.encoded())) { body in
            let decision = try BoundedJSON.decode(Decision.self, from: body)
            guard decision.request == request, decision.question == question else { throw BellError.shape("decision") }
            return decision
        }
    }

    public static func receipts(_ batch: ReceiptBatch) -> HubCall<Done> {
        HubCall(HubRequest(.post, "/v1/receipts", body: batch.body))
    }

    private static func poll<Value: Decodable & Sendable>(
        _ path: String, since: UInt64?, wait: Duration, query: [String], maxReply: Int
    ) -> HubCall<Value> {
        let wait = max(.zero, min(wait, longestWait))
        var query = query
        if let since { query.append("since=\(since)") }
        if wait >= .seconds(1) { query.append("wait=\(wait.components.seconds)") }
        let path = query.isEmpty ? path : "\(path)?\(query.joined(separator: "&"))"
        return HubCall(HubRequest(.get, path, timeout: wait + .seconds(10), maxReply: maxReply))
    }

    /// An agent's identifier comes from a host and may hold any character.
    private static func segment(_ text: String) -> String {
        let plain = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_~")
        return text.addingPercentEncoding(withAllowedCharacters: plain) ?? ""
    }
}
