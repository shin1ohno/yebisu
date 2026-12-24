import Foundation

/// The state of the Live Activity as Apple delivers it: numbers anybody may
/// read, and a sealed part. ActivityKit decodes it, so it accepts whatever it
/// can: a state it refused would leave an old one on the Lock Screen.
public struct FleetContent: Codable, Hashable, Sendable {
    /// Counts up per device, over alerts and activities alike.
    public var seq: UInt64
    public var waiting: Int
    public var working: Int
    public var finished: Int
    public var sealed: String

    public init(seq: UInt64, waiting: Int, working: Int, finished: Int, sealed: String = "") {
        self.seq = seq
        self.waiting = waiting
        self.working = working
        self.finished = finished
        self.sealed = sealed
    }

    private enum CodingKeys: String, CodingKey { case seq, waiting, working, finished, sealed }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let count = { (key: CodingKeys) in Int(clamping: (try? c.decode(UInt32.self, forKey: key)) ?? 0) }
        seq = (try? c.decode(UInt64.self, forKey: .seq)) ?? 0
        waiting = count(.waiting)
        working = count(.working)
        finished = count(.finished)
        sealed = (try? c.decode(String.self, forKey: .sealed)) ?? ""
    }
}

#if os(iOS)
import ActivityKit

/// The one activity of this device. Its name is on the wire as
/// `attributes-type`, so it cannot change.
public struct FleetAttributes: ActivityAttributes {
    public typealias ContentState = FleetContent

    /// The first eight hex digits of the hub's identifier.
    public var hub: String

    public init(hub: HostId) {
        self.hub = String(hub.hex.prefix(8))
    }
}
#endif

/// The sealed part of the activity's state.
public struct FleetDetail: Decodable, Hashable, Sendable {
    /// One host's line. The counts are clamped: `Int` has 32 bits on some watches.
    public struct Row: Decodable, Hashable, Sendable {
        public let name: String
        public let waiting: Int
        public let working: Int
        public let finished: Int
        public let reachable: Bool

        private enum CodingKeys: String, CodingKey { case name, waiting, working, finished, reachable }

        public init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            name = try c.decode(String.self, forKey: .name)
            try SafeText.checkLine("host_name", name, limit: Card.Limit.name)
            waiting = Int(clamping: try c.decode(UInt32.self, forKey: .waiting))
            working = Int(clamping: try c.decode(UInt32.self, forKey: .working))
            finished = Int(clamping: try c.decode(UInt32.self, forKey: .finished))
            reachable = try c.decode(Bool.self, forKey: .reachable)
        }
    }

    static let maxRows = 8

    /// The oldest open question, when it fits.
    public let card: Card?
    public let brief: Brief?
    public let hosts: [Row]
    /// Hosts there was no room for.
    public let moreHosts: Int
    /// The hub's clock.
    public let nowMs: UInt64

    private enum CodingKeys: String, CodingKey {
        case v, card, brief, hosts
        case moreHosts = "more_hosts"
        case nowMs = "now_ms"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        guard try c.decode(Int.self, forKey: .v) == 1 else { throw BellError.version }
        card = try c.decodeIfPresent(Card.self, forKey: .card)
        brief = try c.decodeIfPresent(Brief.self, forKey: .brief)
        hosts = try c.decode([Row].self, forKey: .hosts)
        moreHosts = Int(clamping: try c.decodeIfPresent(UInt32.self, forKey: .moreHosts) ?? 0)
        nowMs = try c.decode(UInt64.self, forKey: .nowMs)
        guard card == nil || brief == nil else { throw BellError.shape("activity") }
        guard hosts.count <= Self.maxRows else { throw BellError.size("hosts") }
    }
}

/// What the activity shows now.
public struct FleetView: Hashable, Sendable {
    /// What the activity is about.
    public enum Subject: Hashable, Sendable {
        case card(Card)
        /// The start of a question whose card did not fit. Only the app can answer it.
        case brief(Brief)
        /// Nothing but numbers: nobody asks, the question has ended, or the sealed
        /// part does not open.
        case numbers
    }

    public let counts: FleetCounts
    public let subject: Subject
    /// `nil` when the sealed part does not open: then only the numbers are shown.
    public let detail: FleetDetail?
    /// What can be pressed. Empty for an outdated state, for a question that has
    /// ended, and whenever the card is not known.
    public let buttons: [Offers.Button]
    /// Why the buttons are fewer than expected.
    public let note: Offers.Note?
    public let isStale: Bool

    /// What may still be pressed where the text has no room in full: only what
    /// refuses. Whoever picks or allows must have seen everything that the answer
    /// covers, and an activity cannot be scrolled.
    public var buttonsBesideCutText: [Offers.Button] {
        buttons.filter { if case let .choice(choice) = $0 { choice.effect == .deny } else { false } }
    }

    /// `ended` says whether this device already knows that a question ended.
    /// Activity buttons run only after an unlock, so their gate is
    /// `Gate.unlockedDevice`. `hubNowMs` is the hub's time now, when it is known.
    public static func of(
        _ content: FleetContent, keys: [any SealKey], isStale: Bool, hubNowMs: UInt64? = nil,
        ended: (QuestionId) -> Bool = { _ in false }
    ) -> Self {
        let detail = content.detail(keys: keys)
        let subject: Subject = if let card = detail?.card {
            ended(card.question) || card.hasExpired(hubNowMs: hubNowMs ?? 0) ? .numbers : .card(card)
        } else {
            detail?.brief.map(Subject.brief) ?? .numbers
        }
        let offers: Offers? = if case let .card(card) = subject, !isStale { Offers.of(card, on: .activity) } else { nil }
        return Self(
            counts: FleetCounts(waiting: content.waiting, working: content.working, finished: content.finished),
            subject: subject, detail: detail, buttons: offers?.buttons ?? [], note: offers?.note, isStale: isStale
        )
    }
}

extension FleetContent {
    /// The sealed part; `nil` when no key of this device opens it.
    func detail(keys: [any SealKey]) -> FleetDetail? {
        keys.lazy.compactMap { key in
            (try? Seal.open(sealed, purpose: .activity, with: key))
                .flatMap { try? BoundedJSON.decode(FleetDetail.self, from: $0, limit: Seal.maxText) }
        }.first
    }

    /// The state to show once this device knows that `question` has ended, until
    /// the hub sends the next one; `nil` when this state is not about it.
    ///
    /// `date` is the time to give the change. ActivityKit drops whatever is older
    /// than what it shows, so the change is dated just after the state it replaces
    /// and before anything the hub sends from the next second on: a later date
    /// could make ActivityKit drop the hub's next question.
    public func without(_ question: QuestionId, keys: [any SealKey]) -> (state: Self, date: Date)? {
        guard let detail = detail(keys: keys), detail.card?.question == question else { return nil }
        var state = self
        state.sealed = ""
        state.waiting = max(0, waiting - 1)
        // The hub dates its pushes in whole seconds.
        return (state, Date(timeIntervalSince1970: Double(detail.nowMs / 1_000) + 0.5))
    }
}
