/// What the app's page of one question shows and allows now.
///
/// It puts together what this device knows of the question, what the hub said when
/// it was asked about this question alone, and how an answer from this page ended.
/// The page draws the result and decides nothing.
public struct QuestionPage: Hashable, Sendable {
    /// Not every question is in the list with its card: a push may have had room
    /// only for the start of it, and a very long state is cut by the hub. The page
    /// then asks for this one question.
    public enum Lookup: Hashable, Sendable {
        /// Not asked, or not answered yet.
        case none
        case found(Card)
        /// The hub does not have it any more.
        case over
        case failed
    }

    public enum Stage: Hashable, Sendable {
        case loading
        /// The hub cannot be asked now, so nobody can tell.
        case unknown
        case open(Offers)
        case terminalOnly
        /// The host speaks for itself, and there is nothing to answer.
        case hostNotice
        /// Its host is out of reach, and with it the agent.
        case hostUnreachable
        case sending
        /// Nobody knows whether an answer arrived. Asking again is safe, a new
        /// answer is not.
        case undecided
        /// The host refused an answer to this very card for a reason that a second
        /// one would not change.
        case refused
        case ended(ClosedReason)
    }

    public let card: Card?
    /// Stands in for a card that is still on its way.
    public let brief: Brief?
    public let stage: Stage
    /// How the last answer ended, as long as that says something about `card`.
    public let report: AnswerReport?

    /// `report` is the end of the last answer to this question and `answered` the
    /// card it was given to. `isSending` covers the moment between the press and
    /// the first word of the feed, in which a second press would be possible.
    public init(
        _ item: QuestionInbox.Item?, lookup: Lookup = .none, report: AnswerReport? = nil, answered: CardDigest? = nil,
        isSending: Bool = false, hubNowMs: UInt64
    ) {
        let found: Card? = if case let .found(card) = lookup { card } else { nil }
        let card = item?.card ?? found
        self.card = card
        brief = card == nil ? item?.brief : nil
        let isAbout = answered == nil || card == nil || answered == card?.digest
        let stage = isSending ? .sending : Self.stage(
            item?.standing, card: card, lookup: lookup, report: report, isAbout: isAbout, hubNowMs: hubNowMs
        )
        self.stage = stage
        self.report = switch stage {
        case .open where !isAbout: nil
        // The hub lists the question again after that answer, so it did not arrive.
        case .open where report?.end == .undecided: nil
        case .sending: nil
        default: report
        }
    }

    private static func stage(
        _ standing: QuestionInbox.Standing?, card: Card?, lookup: Lookup, report: AnswerReport?, isAbout: Bool, hubNowMs: UInt64
    ) -> Stage {
        // The host's own word. The list has it too, unless it never had the question.
        if case let .decided(outcome) = report?.end, let reason = outcome.endsQuestion { return .ended(reason) }
        switch standing {
        case let .ended(reason): return .ended(reason)
        case .sending: return .sending
        case .undecided: return .undecided
        case .hostUnreachable: return .hostUnreachable
        case .open: break
        case nil where report?.end == .undecided: return .undecided
        case .incomplete, nil:
            switch lookup {
            case .none: return .loading
            case .failed: return .unknown
            case .over: return .ended(.unknownQuestion)
            case .found: break
            }
        }
        guard let card else { return .loading }
        if card.hasExpired(hubNowMs: hubNowMs) { return .ended(.expired) }
        if isAbout, let report, report.end != .undecided, !report.mayAnswerAgain { return .refused }
        guard card.isAnswerable else { return card.isHostNotice ? .hostNotice : .terminalOnly }
        return .open(Offers.of(card, on: .app))
    }
}

extension Card {
    /// The complete text, when the card already holds all of it. Then nothing has
    /// to be loaded before a dangerous answer.
    public var wholeText: Evidence? { try? Evidence(body, for: self) }

    /// Whether this answer may be given only by a person who saw the complete text.
    /// `AnswerSigning` has the rule and refuses without it; this lets a page say so
    /// before the press.
    public func needsWholeText(for content: AnswerContent) -> Bool {
        do {
            _ = try AnswerSigning.level(of: content, for: self, on: .app, gate: .unlockedDevice)
            return false
        } catch {
            return error == .needsEvidence
        }
    }
}

extension QuestionInbox {
    /// The open question to go to from this one: the next younger one, and after
    /// the youngest the oldest. `nil` when no other is open.
    public func next(after question: QuestionId) -> QuestionId? {
        let open = open.map(\.question)
        guard let place = open.firstIndex(of: question) else { return open.first }
        let next = open[(place + 1) % open.count]
        return next == question ? nil : next
    }
}
