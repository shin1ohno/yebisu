import Foundation

/// Every question this device knows, put together from the hub's states and from
/// single pushes, whichever arrives first.
///
/// Order is decided without this device's clock. Each request to the hub and
/// each push gets a number from a counter. A state that was asked for after a
/// push arrived is newer than that push, so a question missing in it has ended; a
/// state that was asked for earlier proves nothing about it.
///
/// What a state or a push says can be corrected by a later one: a hub that
/// restarts forgets the questions of other hosts until they connect again. What
/// the host itself decided about a question is final.
public struct QuestionInbox: Codable, Hashable, Sendable {
    /// Ended questions kept for the list of recent ones.
    static let maxEnded = 50
    /// Room for 256 open cards of the largest size.
    static let maxFile = 8 * 1024 * 1024

    public enum Standing: Hashable, Sendable {
        case open
        /// Its host cannot be reached now. It is shown, and an answer is refused.
        case hostUnreachable
        /// Only the start of it is known; the card must be loaded first.
        case incomplete
        /// An answer from this device is on its way.
        case sending
        /// An answer from this device was sent and nobody knows its result.
        case undecided
        case ended(ClosedReason)
    }

    public struct Item: Hashable, Sendable, Identifiable {
        public let question: QuestionId
        public let card: Card?
        /// Stands in for a card that was too long for its push.
        public let brief: Brief?
        public let standing: Standing
        /// The push that announced it, for this device's receipts.
        public let push: PushId?

        public var id: QuestionId { question }
        /// Whether this device may sign an answer to it now.
        public var isAnswerable: Bool { standing == .open && card?.isAnswerable == true }

        /// What can be pressed for it now in one place; nothing unless it is open.
        public func offers(on surface: Surface) -> Offers? {
            guard standing == .open, let card else { return nil }
            return Offers.of(card, on: surface)
        }
    }

    private struct Entry: Codable, Hashable {
        var card: Card?
        var brief: Brief?
        var push: PushId?
        /// The highest push number seen for it.
        var seq: UInt64?
        /// When this device heard of it, on its own counter.
        var heard: UInt64
        var press: Press?
        var pressedAt: UInt64?
        var ended: ClosedReason?
        var endedAt: UInt64?
        /// The host decided it, so nothing opens it again.
        var final = false
    }

    private enum Press: String, Codable { case sending, undecided }

    private var entries: [QuestionId: Entry] = [:]
    /// This device's counter of things that happened.
    private var clock: UInt64 = 0
    private var asked: UInt64 = 0
    /// Whether the newest state listed every open question.
    private var complete = false
    public private(set) var rev: UInt64?
    /// The hub's clock at the newest state.
    public private(set) var stateMs: UInt64?
    public private(set) var hosts: [FleetHost] = []
    /// Cards of the newest state that could not be verified.
    public private(set) var refusedCards = 0
    /// Waiting questions by the hub's last word, which may be more than known.
    private var announced = 0
    /// The highest number of a push. An older one counts what waited earlier.
    private var newestPush: UInt64?

    public init() {}

    /// Call when a request for the state starts, and hand the number back with
    /// its reply.
    public mutating func ask() -> UInt64 {
        clock += 1
        return clock
    }

    /// Takes a state. Returns false when it is older than what is known: both
    /// its request and its revision are. A hub that restarts may count from a
    /// lower revision, so a later request always wins.
    @discardableResult
    public mutating func take(_ state: HubState, askedAt number: UInt64) -> Bool {
        if let rev, state.rev < rev, number < asked { return false }
        asked = max(asked, number)
        rev = state.rev
        stateMs = state.nowMs
        hosts = state.hosts
        refusedCards = state.refusedCards
        complete = !state.cut && state.refusedCards == 0
        for card in state.cards { open(card, heard: number) }
        // A cut state leaves cards out, but its agents still name their questions.
        // Without their cards they are shown as incomplete and loaded when opened.
        let named = state.cut ? state.hosts.flatMap(\.agents).flatMap(\.questions) : []
        for question in named where entries[question] == nil { entries[question] = Entry(heard: number) }
        for question in named { reopen(question, heard: number) }
        announced = Set(state.cards.map(\.question) + named).count
        // An outcome that did not end its question says nothing here.
        for recent in state.recent {
            if let reason = recent.outcome.endsQuestion { end(recent.question, reason, at: number, final: true) }
        }
        let listed = Set(state.cards.map(\.question) + named)
        let away = state.hosts.filter { !$0.reachable }
        let silent = Set(away.flatMap(\.agents).flatMap(\.questions))
            .union(state.cards.filter { card in away.contains { $0.host == card.host } }.map(\.question))
        for (question, entry) in entries {
            if complete, entry.heard < number, !listed.contains(question) {
                end(question, .withdrawn, at: number, final: false)
            }
            // The hub has had its say since that press, and still lists it. Of a host
            // out of reach it only repeats what it knew before.
            if entry.press == .undecided, let pressed = entry.pressedAt, pressed < number, listed.contains(question),
               !silent.contains(question) {
                entries[question]?.press = nil
            }
        }
        forgetOldest()
        return true
    }

    /// Takes a push. One that is not newer than the last one about the same
    /// question changes nothing.
    public mutating func take(_ alert: PushAlert) {
        clock += 1
        if newestPush.map({ alert.seq > $0 }) ?? true {
            newestPush = alert.seq
            // The newest state may be newer still, by the hub's own clock.
            if alert.nowMs >= stateMs ?? 0 { announced = alert.open }
        }
        let known = entries[alert.question]
        if let seq = known?.seq, alert.seq <= seq { return }
        var entry = known ?? Entry(heard: clock)
        entry.seq = alert.seq
        entry.push = alert.push
        entries[alert.question] = entry
        switch alert.content {
        case let .ask(card): open(card, heard: clock)
        case let .askBriefly(brief):
            if entry.card == nil { entries[alert.question]?.brief = brief }
            reopen(alert.question, heard: clock)
        case let .gone(reason, about):
            if entry.card == nil { entries[alert.question]?.brief = entry.brief ?? about }
            end(alert.question, reason, at: clock, final: false)
        }
        // A late push: the hub's newest state was made after it, by the hub's own
        // clock, and does not list the question any more.
        if complete, let stateMs, alert.nowMs <= stateMs, known == nil || known?.ended != nil {
            end(alert.question, .withdrawn, at: clock, final: false)
        }
        forgetOldest()
    }

    /// An answer from this device leaves now.
    public mutating func sending(_ question: QuestionId) {
        clock += 1
        entries[question]?.press = .sending
        entries[question]?.pressedAt = clock
    }

    /// How that answer ended. After `undecided` a second press could answer
    /// twice, so the question stays blocked until a later state still lists it, with
    /// its host in reach.
    public mutating func took(_ report: AnswerReport, for question: QuestionId) {
        clock += 1
        if case let .decided(outcome) = report.end, let reason = outcome.endsQuestion {
            end(question, reason, at: clock, final: true)
        }
        entries[question]?.press = report.end == .undecided ? .undecided : nil
        entries[question]?.pressedAt = clock
    }

    /// For a file. An answer that was on its way when the file was written has
    /// an unknown end, because the process that sent it may be gone.
    public func saved() throws -> Data {
        var copy = self
        for question in entries.keys where entries[question]?.press == .sending {
            copy.entries[question]?.press = .undecided
        }
        return try BoundedJSON.encode(copy)
    }

    /// Reads what `saved` wrote. Every card's digest is checked again.
    public static func restored(from data: Data) throws -> Self {
        try BoundedJSON.decode(Self.self, from: data, limit: maxFile)
    }

    /// Whether the hub counts more waiting questions than this device knows.
    /// Apple keeps only the newest push for a phone without network, so the
    /// others must be loaded.
    public var missesSome: Bool {
        missesQuestions || entries.values.contains { $0.ended == nil && $0.card == nil }
    }

    /// The newest state had no room for everything, so asking again brings no more.
    public var isCut: Bool { stateMs != nil && !complete && refusedCards == 0 }

    /// The same for whole questions: this device cannot even count them.
    public var missesQuestions: Bool { announced > entries.values.count { $0.ended == nil } }

    /// Open questions, oldest first.
    public var open: [Item] {
        items { $0.ended == nil }.sorted {
            ($0.card?.askedMs ?? .max, $0.question) < ($1.card?.askedMs ?? .max, $1.question)
        }
    }

    /// Questions that ended, newest first.
    public var ended: [Item] {
        entries.filter { $0.value.ended != nil }
            .sorted { ($0.value.endedAt ?? 0, $0.key) > ($1.value.endedAt ?? 0, $1.key) }
            .map { item($0.key, $0.value) }
    }

    public func item(_ question: QuestionId) -> Item? {
        entries[question].map { item(question, $0) }
    }

    public var counts: FleetCounts { FleetCounts(hosts.flatMap(\.agents)) }

    /// How old the newest state is, by the hub's clock.
    public func ageMs(hubNowMs: UInt64) -> UInt64? {
        stateMs.map { hubNowMs > $0 ? hubNowMs - $0 : 0 }
    }

    private func items(_ wanted: (Entry) -> Bool) -> [Item] {
        entries.filter { wanted($0.value) }.map { item($0.key, $0.value) }
    }

    private func item(_ question: QuestionId, _ entry: Entry) -> Item {
        Item(
            question: question, card: entry.card, brief: entry.card == nil ? entry.brief : nil,
            standing: standing(entry), push: entry.push
        )
    }

    private func standing(_ entry: Entry) -> Standing {
        if let ended = entry.ended { return .ended(ended) }
        switch entry.press {
        case .sending: return .sending
        case .undecided: return .undecided
        case nil: break
        }
        guard let card = entry.card else { return .incomplete }
        return hosts.first { $0.host == card.host }?.reachable == false ? .hostUnreachable : .open
    }

    private mutating func open(_ card: Card, heard: UInt64) {
        var entry = entries[card.question] ?? Entry(heard: heard)
        entry.card = card
        entry.brief = nil
        entries[card.question] = entry
        reopen(card.question, heard: heard)
    }

    /// Something newer than its end says that the question is open.
    private mutating func reopen(_ question: QuestionId, heard: UInt64) {
        guard var entry = entries[question] else { return }
        entry.heard = max(entry.heard, heard)
        if !entry.final, heard > entry.endedAt ?? 0 {
            entry.ended = nil
            entry.endedAt = nil
        }
        entries[question] = entry
    }

    private mutating func end(_ question: QuestionId, _ reason: ClosedReason, at number: UInt64, final: Bool) {
        guard var entry = entries[question], !entry.final, final || entry.ended == nil else { return }
        entry.ended = reason
        entry.endedAt = number
        entry.final = final
        entry.press = nil
        entries[question] = entry
    }

    private mutating func forgetOldest() {
        let ended = entries.filter { $0.value.ended != nil }
        guard ended.count > Self.maxEnded else { return }
        let byAge = ended.sorted { ($0.value.endedAt ?? 0, $0.key) < ($1.value.endedAt ?? 0, $1.key) }
        for (question, _) in byAge.prefix(ended.count - Self.maxEnded) { entries[question] = nil }
    }
}
