import Foundation

/// One thing a person can pick.
public struct CardChoice: Codable, Hashable, Sendable, Identifiable {
    public enum Effect: String, Codable, Sendable {
        case allow
        /// Also writes a permission that outlives this question.
        case allowMore = "allow_more"
        case deny
        case pick

        /// Whether it lets an agent do something. Such a choice is never the
        /// first action of a notice, and never one a double tap runs.
        public var allows: Bool { self == .allow || self == .allowMore }
    }

    public let id: String
    public let label: String
    public let effect: Effect
    /// The least trust an answer with this choice must prove.
    public let need: TrustLevel

    public init(id: String, label: String, effect: Effect, need: TrustLevel) {
        self.id = id
        self.label = label
        self.effect = effect
        self.need = need
    }
}

public struct CardPart: Codable, Hashable, Sendable {
    public let header: String
    public let text: String
    /// Several choices may be picked.
    public let multi: Bool
    /// The person may answer in their own words.
    public let custom: Bool
    public let choices: [CardChoice]

    public init(header: String = "", text: String, multi: Bool = false, custom: Bool = false, choices: [CardChoice]) {
        self.header = header
        self.text = text
        self.multi = multi
        self.custom = custom
        self.choices = choices
    }
}

/// A question as every device shows it.
///
/// A card is checked whenever it is decoded, its digest included, so code that
/// holds one may show it and sign for it. There is no way to hold a card that
/// differs from what its digest covers.
public struct Card: Hashable, Sendable, Identifiable {
    public enum Kind: String, Codable, Sendable, CaseIterable {
        /// A tool call that waits for permission.
        case approval
        /// The agent's own question with options.
        case choice
        /// A plan that waits for approval.
        case plan
        /// The agent waits for free text.
        case text
    }

    public enum Limit {
        public static let parts = 4
        public static let choices = 8
        public static let title = 96
        public static let body = 900
        public static let text = 360
        public static let label = 96
        public static let header = 48
        public static let name = 64
        static let choiceId = 8
    }

    public let question: QuestionId
    public let host: HostId
    public let hostName: String
    public let agent: String
    public let place: String
    public let kind: Kind
    public let title: String
    public let body: String
    /// The body is shorter than what the agent asked about; the evidence is whole.
    public let bodyCut: Bool
    public let parts: [CardPart]
    public let reply: ReplyNeed
    public let evidence: EvidenceHash
    public let askedMs: UInt64
    public let expiresMs: UInt64
    public let digest: CardDigest

    public var id: QuestionId { question }

    /// Whether its time is over, by the hub's clock. The host decides; this only
    /// keeps a device from offering what cannot succeed.
    public func hasExpired(hubNowMs: UInt64) -> Bool { hubNowMs >= expiresMs }

    /// All choices of all parts, in the order they are shown.
    public var choices: [CardChoice] { parts.flatMap(\.choices) }

    /// Makes a card as a host does, for samples and tests. It answers nothing:
    /// no host knows its question.
    public init(
        question: QuestionId, host: HostId, hostName: String, agent: String, place: String,
        kind: Kind, title: String, body: String, bodyCut: Bool = false, parts: [CardPart],
        reply: ReplyNeed, evidence: EvidenceHash, askedMs: UInt64, expiresMs: UInt64
    ) throws {
        try self.init(
            question: question, host: host, hostName: hostName, agent: agent, place: place,
            kind: kind, title: title, body: body, bodyCut: bodyCut, parts: parts, reply: reply,
            evidence: evidence, askedMs: askedMs, expiresMs: expiresMs, digest: nil
        )
    }

    /// The only way to a card. Without a digest it is computed.
    private init(
        question: QuestionId, host: HostId, hostName: String, agent: String, place: String,
        kind: Kind, title: String, body: String, bodyCut: Bool, parts: [CardPart],
        reply: ReplyNeed, evidence: EvidenceHash, askedMs: UInt64, expiresMs: UInt64, digest: CardDigest?
    ) throws {
        self.question = question
        self.host = host
        self.hostName = hostName
        self.agent = agent
        self.place = place
        self.kind = kind
        self.title = title
        self.body = body
        self.bodyCut = bodyCut
        self.parts = parts
        self.reply = reply
        self.evidence = evidence
        self.askedMs = askedMs
        self.expiresMs = expiresMs
        let bytes = Self.digestBytes(
            question: question, host: host, hostName: hostName, agent: agent, place: place,
            kind: kind, title: title, body: body, bodyCut: bodyCut, parts: parts, reply: reply,
            evidence: evidence, askedMs: askedMs, expiresMs: expiresMs
        )
        let computed = try CardDigest(bytes: Framed.sha256(bytes))
        self.digest = digest ?? computed
        try checkContent()
        guard self.digest == computed else { throw BellError.digest }
    }

    /// The bytes the digest is made of: everything a person sees or presses.
    public var digestBytes: Data {
        Self.digestBytes(
            question: question, host: host, hostName: hostName, agent: agent, place: place,
            kind: kind, title: title, body: body, bodyCut: bodyCut, parts: parts, reply: reply,
            evidence: evidence, askedMs: askedMs, expiresMs: expiresMs
        )
    }

    private static func digestBytes(
        question: QuestionId, host: HostId, hostName: String, agent: String, place: String,
        kind: Kind, title: String, body: String, bodyCut: Bool, parts: [CardPart],
        reply: ReplyNeed, evidence: EvidenceHash, askedMs: UInt64, expiresMs: UInt64
    ) -> Data {
        var framed = Framed(.card)
        framed.bytes(question.bytes)
        framed.bytes(host.bytes)
        framed.text(hostName)
        framed.text(agent)
        framed.text(place)
        framed.text(kind.rawValue)
        framed.text(title)
        framed.text(body)
        framed.flag(bodyCut)
        framed.count(parts.count)
        for part in parts {
            framed.text(part.header)
            framed.text(part.text)
            framed.flag(part.multi)
            framed.flag(part.custom)
            framed.count(part.choices.count)
            for choice in part.choices {
                framed.text(choice.id)
                framed.text(choice.label)
                framed.text(choice.effect.rawValue)
                framed.text(choice.need.rawValue)
            }
        }
        framed.text(reply.rawValue)
        framed.bytes(evidence.bytes)
        framed.u64(askedMs)
        framed.u64(expiresMs)
        return framed.data
    }

    /// The contract's limits and shape.
    private func checkContent() throws {
        try SafeText.checkLine("host_name", hostName, limit: Limit.name)
        try SafeText.checkLine("agent", agent, limit: Limit.name)
        try SafeText.checkLine("place", place, limit: Limit.name)
        try SafeText.checkLine("title", title, limit: Limit.title)
        try SafeText.check("body", body, limit: Limit.body)
        guard parts.count <= Limit.parts else { throw BellError.size("parts") }
        if kind == .approval || kind == .plan, parts.count != 1 { throw BellError.shape("parts") }
        var seen: Set<String> = []
        for part in parts {
            try SafeText.checkLine("header", part.header, limit: Limit.header)
            try SafeText.check("text", part.text, limit: Limit.text)
            guard part.choices.count <= Limit.choices else { throw BellError.size("choices") }
            for choice in part.choices { try check(choice, seen: &seen) }
        }
        guard expiresMs > askedMs else { throw BellError.shape("expiry") }
    }

    private func check(_ choice: CardChoice, seen: inout Set<String>) throws {
        try SafeText.checkLine("label", choice.label, limit: Limit.label)
        let named = !choice.id.isEmpty && choice.id.utf8.count <= Limit.choiceId
            && choice.id.utf8.allSatisfy(Self.isAlphanumeric)
        guard named, !choice.label.isEmpty, seen.insert(choice.id).inserted else {
            throw BellError.shape("choice")
        }
        // A lasting permission, or a call whose text nobody saw in full. A cut
        // plan needs only what its card says: approving one runs nothing, because
        // every later call still asks.
        let grave = choice.effect == .allowMore || (bodyCut && kind != .plan && choice.effect == .allow)
        if grave, choice.need != .presence { throw BellError.shape("need") }
    }

    private static func isAlphanumeric(_ byte: UInt8) -> Bool {
        switch byte {
        case UInt8(ascii: "a")...UInt8(ascii: "z"), UInt8(ascii: "A")...UInt8(ascii: "Z"),
             UInt8(ascii: "0")...UInt8(ascii: "9"): true
        default: false
        }
    }
}

extension Card: Codable {
    enum CodingKeys: String, CodingKey {
        case v, question, host, agent, place, kind, title, body, parts, reply, evidence, digest
        case hostName = "host_name"
        case bodyCut = "body_cut"
        case askedMs = "asked_ms"
        case expiresMs = "expires_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        try self.init(
            question: c.decode(QuestionId.self, forKey: .question),
            host: c.decode(HostId.self, forKey: .host),
            hostName: c.decode(String.self, forKey: .hostName),
            agent: c.decode(String.self, forKey: .agent),
            place: c.decode(String.self, forKey: .place),
            kind: c.decode(Kind.self, forKey: .kind),
            title: c.decode(String.self, forKey: .title),
            body: c.decode(String.self, forKey: .body),
            bodyCut: c.decode(Bool.self, forKey: .bodyCut),
            parts: c.decode([CardPart].self, forKey: .parts),
            reply: c.decode(ReplyNeed.self, forKey: .reply),
            evidence: c.decode(EvidenceHash.self, forKey: .evidence),
            askedMs: c.decode(UInt64.self, forKey: .askedMs),
            expiresMs: c.decode(UInt64.self, forKey: .expiresMs),
            digest: c.decode(CardDigest.self, forKey: .digest)
        )
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(1, forKey: .v)
        try c.encode(question, forKey: .question)
        try c.encode(host, forKey: .host)
        try c.encode(hostName, forKey: .hostName)
        try c.encode(agent, forKey: .agent)
        try c.encode(place, forKey: .place)
        try c.encode(kind, forKey: .kind)
        try c.encode(title, forKey: .title)
        try c.encode(body, forKey: .body)
        try c.encode(bodyCut, forKey: .bodyCut)
        try c.encode(parts, forKey: .parts)
        try c.encode(reply, forKey: .reply)
        try c.encode(evidence, forKey: .evidence)
        try c.encode(askedMs, forKey: .askedMs)
        try c.encode(expiresMs, forKey: .expiresMs)
        try c.encode(digest, forKey: .digest)
    }
}

/// What a card asks, without anything to press and without a digest. It comes
/// in place of a card too long for a push; the device loads the card to answer.
public struct Brief: Codable, Hashable, Sendable {
    public let title: String
    /// The start of the text; ends in `…` when more follows.
    public let body: String
    public let hostName: String
    public let agent: String
    public let place: String

    enum CodingKeys: String, CodingKey {
        case title, body, agent, place
        case hostName = "host_name"
    }

    public init(title: String, body: String, hostName: String, agent: String, place: String) throws {
        self.title = title
        self.body = body
        self.hostName = hostName
        self.agent = agent
        self.place = place
        try SafeText.checkLine("title", title, limit: Card.Limit.title)
        try SafeText.check("body", body, limit: Card.Limit.body)
        try SafeText.checkLine("host_name", hostName, limit: Card.Limit.name)
        try SafeText.checkLine("agent", agent, limit: Card.Limit.name)
        try SafeText.checkLine("place", place, limit: Card.Limit.name)
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        try self.init(
            title: c.decode(String.self, forKey: .title),
            body: c.decode(String.self, forKey: .body),
            hostName: c.decode(String.self, forKey: .hostName),
            agent: c.decode(String.self, forKey: .agent),
            place: c.decode(String.self, forKey: .place)
        )
    }
}
