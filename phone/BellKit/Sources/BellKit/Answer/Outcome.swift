import Foundation

/// What became of one press, as the host decided it. Every case is final.
public enum Outcome: Hashable, Sendable {
    /// The agent itself was seen to have taken this answer.
    case applied
    /// A device allowed this call and the agent was seen starting exactly it. The
    /// agent names who decided only when the call has ended, so that comes later;
    /// the allowed work is under way.
    case started
    /// Somebody at the terminal was faster; the agent dropped the answer.
    case lost
    /// Neither was seen in time. It is never sent to the agent again.
    case unknown
    case closed(ClosedReason)
    /// The device saw something else than what is open.
    case changed
    case notOffered
    case needsMoreTrust
    case unauthorized
    case malformed
    /// The question lives on another host that cannot be reached now.
    case hostUnreachable
    /// A word of a newer host. It never counts as a success, and not as the end of
    /// the question either: the person looks at the terminal, and the next state
    /// says whether the question is still open.
    case other
}

extension Outcome: Codable {
    private enum CodingKeys: String, CodingKey { case result, detail }

    private var word: String {
        switch self {
        case .applied: "applied"
        case .started: "started"
        case .lost: "lost"
        case .unknown: "unknown"
        case .closed: "closed"
        case .changed: "changed"
        case .notOffered: "not_offered"
        case .needsMoreTrust: "needs_more_trust"
        case .unauthorized: "unauthorized"
        case .malformed: "malformed"
        case .hostUnreachable: "host_unreachable"
        case .other: "other"
        }
    }

    private static let plain: [Self] = [
        .applied, .started, .lost, .unknown, .changed, .notOffered, .needsMoreTrust, .unauthorized, .malformed,
        .hostUnreachable,
    ]

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let word = try c.decode(String.self, forKey: .result)
        if word == "closed" {
            self = .closed(try c.decodeIfPresent(ClosedReason.self, forKey: .detail) ?? .withdrawn)
        } else {
            self = Self.plain.first { $0.word == word } ?? .other
        }
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(word, forKey: .result)
        if case let .closed(reason) = self { try c.encode(reason, forKey: .detail) }
    }

    /// Whether the question can take no other answer after this one.
    public var endsQuestion: ClosedReason? {
        switch self {
        case .applied, .started: .answered
        case .lost: .answeredAtTerminal
        case .unknown: .withdrawn
        case let .closed(reason): reason
        case .changed, .notOffered, .needsMoreTrust, .unauthorized, .malformed, .hostUnreachable, .other: nil
        }
    }
}

/// The host's reply to an answer.
public struct Decision: Hashable, Sendable, Decodable {
    public let request: RequestId
    public let question: QuestionId
    public let outcome: Outcome
    /// The hub's clock.
    public let nowMs: UInt64

    private enum CodingKeys: String, CodingKey {
        case v, request, question
        case nowMs = "now_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        request = try c.decode(RequestId.self, forKey: .request)
        question = try c.decode(QuestionId.self, forKey: .question)
        nowMs = try c.decode(UInt64.self, forKey: .nowMs)
        outcome = try Outcome(from: decoder)
    }
}
