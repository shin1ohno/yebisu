import Foundation

/// What the widgets of the Home Screen and the Lock Screen show: how many
/// questions wait, the oldest of them, and how old this knowledge is.
public struct WaitingSummary: Hashable, Sendable {
    public struct Row: Hashable, Sendable, Identifiable {
        public let id: QuestionId
        public let title: String
        public let origin: String
        /// Its host cannot be reached now, so an answer would be refused.
        public let hostUnreachable: Bool
    }

    /// As many as the largest widget lists.
    static let maxRows = 4
    /// A hub that sent nothing for this long is asked by the widget itself. An
    /// agent may have gone on, and the push that said so may be lost.
    static let oldMs: UInt64 = 20 * 60 * 1_000

    public let waiting: Int
    /// The oldest questions.
    public let rows: [Row]
    /// When the hub was heard last, by this device's clock.
    public let heard: Date?

    /// The widgets' next pictures: one for now, and one for every moment at which a
    /// question expires.
    public static func timeline(
        _ inbox: QuestionInbox, lastPush: QuestionStore.LastPush?, clock: ClockSample?, nowMs: UInt64
    ) -> [(date: Date, summary: Self)] {
        let atDevice = { (hubMs: UInt64) in clock?.deviceMs(atHub: hubMs) ?? hubMs }
        let ends = Set(inbox.open.compactMap(\.card).map { atDevice($0.expiresMs) })
        let moments = [nowMs] + ends.filter { $0 > nowMs }.sorted().prefix(maxRows)
        let heard = heardMs(inbox, lastPush, clock).map(date)
        return moments.map { ms in
            let hubMs = clock?.hubMs(atDevice: ms) ?? ms
            let open = inbox.open.filter { !($0.card?.hasExpired(hubNowMs: hubMs) ?? false) }
            return (date(ms), Self(waiting: open.count, rows: open.prefix(maxRows).compactMap(Row.init), heard: heard))
        }
    }

    /// Whether the hub should be asked before anything is drawn: nothing was heard
    /// for a while, or it counts more questions than this device knows.
    public static func isOutdated(
        _ inbox: QuestionInbox, lastPush: QuestionStore.LastPush?, clock: ClockSample?, nowMs: UInt64
    ) -> Bool {
        guard !inbox.missesQuestions, let heard = heardMs(inbox, lastPush, clock) else { return true }
        return nowMs > heard && nowMs - heard > oldMs
    }

    /// For the gallery, where the owner picks a widget.
    public static func sample(nowMs: UInt64) -> Self {
        guard let world = try? SampleWorld(.list, nowMs: nowMs) else { return Self(waiting: 0, rows: [], heard: nil) }
        var inbox = QuestionInbox()
        inbox.take(HubState(rev: 1, nowMs: nowMs, cards: world.cards, hosts: world.hosts), askedAt: inbox.ask())
        return timeline(inbox, lastPush: nil, clock: nil, nowMs: nowMs)[0].summary
    }

    private static func heardMs(
        _ inbox: QuestionInbox, _ push: QuestionStore.LastPush?, _ clock: ClockSample?
    ) -> UInt64? {
        let state = inbox.stateMs.map { clock?.deviceMs(atHub: $0) ?? $0 }
        // A push that did not open says nothing about the hub.
        let push = push.flatMap { $0.sentMs == nil ? nil : $0.atMs }
        return [state, push].compactMap(\.self).max()
    }

    private static func date(_ ms: UInt64) -> Date { Date(timeIntervalSince1970: Double(ms) / 1_000) }
}

extension WaitingSummary.Row {
    init?(_ item: QuestionInbox.Item) {
        let text: CardText
        if let card = item.card { text = CardText(card) } else if let brief = item.brief { text = CardText(brief) } else { return nil }
        self.init(
            id: item.question, title: text.title, origin: text.origin, hostUnreachable: item.standing == .hostUnreachable
        )
    }
}
