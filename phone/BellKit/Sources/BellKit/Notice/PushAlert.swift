import Foundation

/// Why a question no longer takes an answer.
public enum ClosedReason: String, Codable, Hashable, Sendable, CaseIterable {
    /// A device answered it.
    case answered
    /// Somebody answered at the terminal, or the agent went on by itself.
    case answeredAtTerminal = "answered_at_terminal"
    case expired
    /// The agent or its terminal is gone, or the host may have missed a change.
    case withdrawn
    /// Not a question of this run of the host program.
    case unknownQuestion = "unknown_question"

    /// A word of a newer host still means that the question ended.
    public init(from decoder: Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .withdrawn
    }
}

/// The sealed part of an alert push.
public struct PushAlert: Hashable, Sendable {
    public enum Content: Hashable, Sendable {
        /// An agent asks.
        case ask(Card)
        /// An agent asks, and the card did not fit; the device loads it.
        case askBriefly(Brief)
        /// The question ended; its notice is to be replaced.
        case gone(ClosedReason, about: Brief?)
    }

    public let push: PushId
    /// Counts up per device. It orders the pushes about one question.
    public let seq: UInt64
    public let question: QuestionId
    public let content: Content
    /// Questions that wait now, this one included.
    public let open: Int
    /// The hub's clock.
    public let nowMs: UInt64

    public init(push: PushId, seq: UInt64, question: QuestionId, content: Content, open: Int, nowMs: UInt64) {
        self.push = push
        self.seq = seq
        self.question = question
        self.content = content
        self.open = open
        self.nowMs = nowMs
    }
}

extension PushAlert: Decodable {
    private enum CodingKeys: String, CodingKey {
        case v, push, seq, type, card, brief, question, result, open
        case nowMs = "now_ms"
    }

    private enum AlertType: String, Decodable { case ask, gone }

    /// Reads exactly the two shapes of the contract. A question that ended never
    /// has a card, so nothing here could offer an answer to it.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        question = try c.decode(QuestionId.self, forKey: .question)
        let card = try c.decodeIfPresent(Card.self, forKey: .card)
        let brief = try c.decodeIfPresent(Brief.self, forKey: .brief)
        let result = try c.decodeIfPresent(ClosedReason.self, forKey: .result)
        switch (try c.decode(AlertType.self, forKey: .type), card, brief, result) {
        case let (.ask, card?, nil, nil):
            guard card.question == question else { throw BellError.shape("alert") }
            content = .ask(card)
        case let (.ask, nil, brief?, nil): content = .askBriefly(brief)
        case let (.gone, nil, brief, result?): content = .gone(result, about: brief)
        default: throw BellError.shape("alert")
        }
        push = try c.decode(PushId.self, forKey: .push)
        seq = try c.decode(UInt64.self, forKey: .seq)
        open = Int(clamping: try c.decode(UInt32.self, forKey: .open))
        nowMs = try c.decode(UInt64.self, forKey: .nowMs)
    }
}

/// An alert push as Apple delivers it: an opaque number and a sealed text.
public struct SealedAlert: Hashable, Sendable {
    /// Beside the seal as well as inside it, so that a push that cannot be
    /// opened can still be named in a receipt.
    public let push: PushId?
    public let sealed: String?
    /// Whether it was sent to change the list only, without sound and light. The
    /// hub sends the end of a question so. It is known without opening the push.
    public let isQuiet: Bool

    public init(push: PushId?, sealed: String?, isQuiet: Bool = false) {
        self.push = push
        self.sealed = sealed
        self.isQuiet = isQuiet
    }

    /// Reads a notification's `userInfo`.
    public init(userInfo: [AnyHashable: Any]) {
        push = (userInfo["push"] as? String).flatMap { try? PushId(hex: $0) }
        sealed = userInfo["sealed"] as? String
        isQuiet = (userInfo["aps"] as? [AnyHashable: Any])?["interruption-level"] as? String == "passive"
    }

    /// The alert, and the hub whose key opened it. A key that cannot be used is
    /// passed over: one broken pairing must not silence the others.
    public func open(with keys: [any SealKey]) throws -> (hub: HostId, alert: PushAlert) {
        guard let sealed else { throw BellError.open }
        for key in keys {
            guard let plain = try? Seal.open(sealed, purpose: .alert, with: key) else { continue }
            let alert = try BoundedJSON.decode(PushAlert.self, from: plain, limit: Seal.maxText)
            guard push == nil || push == alert.push else { throw BellError.shape("alert") }
            return (key.hub, alert)
        }
        throw BellError.open
    }
}
