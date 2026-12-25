import Foundation

/// Where a press was handled. iOS does not say whether a press under a mirrored
/// notice came from the phone or the watch, so `notice` covers both.
public enum Surface: String, Codable, Sendable, CaseIterable {
    case notice, activity, app
    case watchApp = "watch_app"
}

/// The answer to one part of a question.
public struct PartAnswer: Codable, Hashable, Sendable {
    public var choices: [String]
    public var text: String?

    public init(choices: [String] = [], text: String? = nil) {
        self.choices = choices
        self.text = text
    }

    private enum CodingKeys: String, CodingKey { case choices, text }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(choices, forKey: .choices)
        try c.encode(text, forKey: .text)
    }
}

/// Why an answer does not fit the card it names, in the host's words.
public enum Misfit: Error, Hashable, Sendable {
    /// The card is another one than the answer names.
    case changed
    /// A choice, a count or a text the card does not offer.
    case notOffered
    /// The level proves less than the choice needs.
    case needsMoreTrust
}

/// A signed answer, complete in itself. The phone, the hub or a watch link may
/// carry it, and none of them can change it or use it for another question.
public struct AnswerEnvelope: Hashable, Sendable {
    /// Room for four texts of the longest size, escaped.
    static let maxJSON = 32 * 1024

    public let device: DeviceId
    public let level: TrustLevel
    public let question: QuestionId
    public let host: HostId
    public let digest: CardDigest
    /// One entry per part, or empty when `reply` holds free text.
    public let answers: [PartAnswer]
    public let reply: String?
    public let request: RequestId
    /// This device's clock. The host records it and never trusts it.
    public let sentMs: UInt64
    public let surface: String
    /// `r || s` in base64url; empty until it is signed.
    public internal(set) var signature: String

    var content: AnswerContent { AnswerContent(answers: answers, reply: reply) }

    /// The bytes a device signs.
    public var signedBytes: Data {
        var framed = Framed(.answer)
        framed.bytes(host.bytes)
        framed.bytes(device.bytes)
        framed.text(level.rawValue)
        framed.bytes(question.bytes)
        framed.bytes(digest.bytes)
        framed.count(answers.count)
        for part in answers {
            framed.count(part.choices.count)
            for choice in part.choices { framed.text(choice) }
            framed.flag(part.text != nil)
            framed.text(part.text ?? "")
        }
        framed.flag(reply != nil)
        framed.text(reply ?? "")
        framed.bytes(request.bytes)
        framed.u64(sentMs)
        framed.text(surface)
        return framed.data
    }

    /// Shape and limits only, as the host checks them first.
    public func check() throws {
        guard answers.count <= Card.Limit.parts else { throw BellError.size("answers") }
        for part in answers {
            guard part.choices.count <= Card.Limit.choices else { throw BellError.size("choices") }
            if let text = part.text { try ReplyText.check(text) }
        }
        if let reply { try ReplyText.check(reply) }
        guard (reply != nil) == answers.isEmpty else { throw BellError.shape("answer") }
        try Self.checkSurface(surface)
    }

    /// A short word: it is written to the host record, where no text may go.
    static func checkSurface(_ surface: String) throws {
        let word = (1...16).contains(surface.utf8.count)
            && surface.utf8.allSatisfy { (UInt8(ascii: "a")...UInt8(ascii: "z")).contains($0) || $0 == UInt8(ascii: "_") }
        guard word else { throw BellError.shape("surface") }
    }

    /// Why the host would refuse this answer to `card`; `nil` when it fits. The
    /// same rules as the host's, so a press that cannot count is never sent.
    public func misfit(for card: Card) -> Misfit? {
        guard question == card.question, host == card.host, digest == card.digest else { return .changed }
        do {
            let need = try AnswerContent(answers: answers, reply: reply).need(for: card)
            return level >= need ? nil : .needsMoreTrust
        } catch {
            return error
        }
    }

    /// The JSON to send. Every retry sends these same bytes.
    public func encoded() throws -> Data {
        try BoundedJSON.encode(self)
    }

    public static func decode(_ data: Data) throws -> Self {
        let envelope = try BoundedJSON.decode(Self.self, from: data, limit: maxJSON)
        try envelope.check()
        return envelope
    }
}

extension AnswerEnvelope: Codable {
    private enum CodingKeys: String, CodingKey {
        case v, device, level, question, host, digest, answers, reply, request, surface, signature
        case sentMs = "sent_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        device = try c.decode(DeviceId.self, forKey: .device)
        level = try c.decode(TrustLevel.self, forKey: .level)
        question = try c.decode(QuestionId.self, forKey: .question)
        host = try c.decode(HostId.self, forKey: .host)
        digest = try c.decode(CardDigest.self, forKey: .digest)
        answers = try c.decode([PartAnswer].self, forKey: .answers)
        reply = try c.decodeIfPresent(String.self, forKey: .reply)
        request = try c.decode(RequestId.self, forKey: .request)
        sentMs = try c.decode(UInt64.self, forKey: .sentMs)
        surface = try c.decode(String.self, forKey: .surface)
        signature = try c.decode(String.self, forKey: .signature)
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(1, forKey: .v)
        try c.encode(device, forKey: .device)
        try c.encode(level, forKey: .level)
        try c.encode(question, forKey: .question)
        try c.encode(host, forKey: .host)
        try c.encode(digest, forKey: .digest)
        try c.encode(answers, forKey: .answers)
        try c.encode(reply, forKey: .reply)
        try c.encode(request, forKey: .request)
        try c.encode(sentMs, forKey: .sentMs)
        try c.encode(surface, forKey: .surface)
        try c.encode(signature, forKey: .signature)
    }
}
