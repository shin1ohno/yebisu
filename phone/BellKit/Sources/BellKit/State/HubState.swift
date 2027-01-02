import Foundation

public enum AgentState: String, Codable, Sendable, CaseIterable {
    case working
    /// Waiting for a person, whether or not a device can answer it.
    case waiting
    /// Finished, and nobody has looked at it yet.
    case finished
    case idle
    case unknown

    public init(from decoder: Decoder) throws {
        self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
    }
}

/// One agent of one host. Its texts are cleaned here: a host names its agents,
/// and nobody has checked those names for this device.
public struct Agent: Hashable, Sendable, Identifiable {
    /// Opaque, stable while the terminal lives, unique on its host only.
    public let id: String
    /// `claude`, `codex`, ...
    public let name: String
    /// Where it runs, for a person: workspace or folder.
    public let place: String
    public let state: AgentState
    public let sinceMs: UInt64
    /// Its open questions. Parallel tool calls each ask their own.
    public let questions: [QuestionId]
    /// Whether the app may open its terminal.
    public let terminal: Bool

    public init(
        id: String, name: String, place: String, state: AgentState, sinceMs: UInt64,
        questions: [QuestionId] = [], terminal: Bool = false
    ) {
        self.id = id
        self.name = SafeText.line(name, limit: Card.Limit.name)
        self.place = SafeText.line(place, limit: Card.Limit.name)
        self.state = state
        self.sinceMs = sinceMs
        self.questions = questions
        self.terminal = terminal
    }
}

extension Agent: Codable {
    private enum CodingKeys: String, CodingKey {
        case id, name, place, state, questions, question, terminal
        case sinceMs = "since_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let id = try c.decode(String.self, forKey: .id)
        guard (1...256).contains(id.utf8.count), !id.unicodeScalars.contains(where: SafeText.isControl) else {
            throw BellError.identifier("agent")
        }
        // The first version of the contract had room for one question.
        let one = try c.decodeIfPresent(QuestionId.self, forKey: .question).map { [$0] }
        self.init(
            id: id,
            name: try c.decode(String.self, forKey: .name),
            place: try c.decode(String.self, forKey: .place),
            state: try c.decode(AgentState.self, forKey: .state),
            sinceMs: try c.decode(UInt64.self, forKey: .sinceMs),
            questions: try c.decodeIfPresent([QuestionId].self, forKey: .questions) ?? one ?? [],
            terminal: try c.decode(Bool.self, forKey: .terminal)
        )
    }

    public func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(name, forKey: .name)
        try c.encode(place, forKey: .place)
        try c.encode(state, forKey: .state)
        try c.encode(sinceMs, forKey: .sinceMs)
        try c.encode(questions, forKey: .questions)
        try c.encode(terminal, forKey: .terminal)
    }
}

/// One host behind the hub, or the hub itself.
public struct FleetHost: Hashable, Sendable, Identifiable {
    public let host: HostId
    public let name: String
    public let epoch: Epoch
    /// False while its link is down: the rest is then the last known state.
    public let reachable: Bool
    public let agents: [Agent]

    public var id: HostId { host }

    public init(host: HostId, name: String, epoch: Epoch, reachable: Bool, agents: [Agent]) {
        self.host = host
        self.name = SafeText.line(name, limit: Card.Limit.name)
        self.epoch = epoch
        self.reachable = reachable
        self.agents = agents
    }
}

extension FleetHost: Codable {
    private enum CodingKeys: String, CodingKey { case host, name, epoch, reachable, agents }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            host: try c.decode(HostId.self, forKey: .host),
            name: try c.decode(String.self, forKey: .name),
            epoch: try c.decode(Epoch.self, forKey: .epoch),
            reachable: try c.decode(Bool.self, forKey: .reachable),
            agents: try c.decode(Lossy<Agent>.self, forKey: .agents).elements
        )
    }
}

/// What became of a recent question, so that an app that was closed can show it.
public struct RecentQuestion: Codable, Hashable, Sendable {
    public let question: QuestionId
    public let host: HostId
    /// The press that ended it, when a device did.
    public let request: RequestId?
    public let outcome: Outcome
    /// The hub's clock.
    public let atMs: UInt64

    enum CodingKeys: String, CodingKey {
        case question, host, request, outcome
        case atMs = "at_ms"
    }

    public init(question: QuestionId, host: HostId, request: RequestId?, outcome: Outcome, atMs: UInt64) {
        self.question = question
        self.host = host
        self.request = request
        self.outcome = outcome
        self.atMs = atMs
    }
}

/// `GET /v1/state`: everything a device needs after any length of silence.
public struct HubState: Hashable, Sendable {
    /// Changes with every change of the rest.
    public let rev: UInt64
    /// The hub's clock when it replied.
    public let nowMs: UInt64
    /// Open questions, oldest first.
    public let cards: [Card]
    public let hosts: [FleetHost]
    public let recent: [RecentQuestion]
    /// Something did not fit into the reply, so what is missing may still exist.
    public let cut: Bool
    /// Cards this device could not verify and does not show.
    public let refusedCards: Int
    /// The watches of this phone that are paired. `nil` from a hub that does not say.
    public let watches: [EnrolledWatch]?

    public init(
        rev: UInt64, nowMs: UInt64, cards: [Card], hosts: [FleetHost], recent: [RecentQuestion] = [],
        cut: Bool = false, refusedCards: Int = 0, watches: [EnrolledWatch]? = nil
    ) {
        self.rev = rev
        self.nowMs = nowMs
        self.cards = cards
        self.hosts = hosts
        self.recent = recent
        self.cut = cut
        self.refusedCards = refusedCards
        self.watches = watches
    }
}

extension HubState: Decodable {
    private enum CodingKeys: String, CodingKey {
        case v, rev, cards, hosts, recent, cut, watches
        case nowMs = "now_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        let cards = try c.decode(Lossy<Card>.self, forKey: .cards)
        self.init(
            rev: try c.decode(UInt64.self, forKey: .rev),
            nowMs: try c.decode(UInt64.self, forKey: .nowMs),
            cards: cards.elements,
            hosts: try c.decode(Lossy<FleetHost>.self, forKey: .hosts).elements,
            recent: try c.decode(Lossy<RecentQuestion>.self, forKey: .recent).elements,
            cut: try c.decodeIfPresent(Bool.self, forKey: .cut) ?? false,
            refusedCards: cards.refused,
            watches: try c.decodeIfPresent(Lossy<EnrolledWatch>.self, forKey: .watches)?.elements
        )
    }
}

/// Agents by what they do, over any number of hosts.
public struct FleetCounts: Codable, Hashable, Sendable {
    public var waiting = 0
    public var working = 0
    public var finished = 0

    public init(waiting: Int = 0, working: Int = 0, finished: Int = 0) {
        self.waiting = waiting
        self.working = working
        self.finished = finished
    }

    public init(_ agents: some Sequence<Agent>) {
        for agent in agents {
            switch agent.state {
            case .waiting: waiting += 1
            case .working: working += 1
            case .finished: finished += 1
            case .idle, .unknown: break
            }
        }
    }
}
