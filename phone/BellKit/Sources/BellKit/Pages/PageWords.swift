/// Words that the pages share with the notices, so that a question has the same
/// name on the Lock Screen and in the app.
extension Card.Kind {
    public var label: String {
        switch self {
        case .approval: "許可の確認"
        case .choice: "質問"
        case .plan: "計画の確認"
        case .text: "返信待ち"
        }
    }
}

extension Card {
    /// What is asked, in one line.
    public var heading: String { NoticeText.title(self) }
    /// Which agent asks, and where it runs.
    public var asker: String { NoticeText.subtitle(agent: agent, place: place, hostName: hostName) }
    /// The name of a page about it.
    public var pageName: String { isHostNotice ? "お知らせ" : kind.label }
}

extension Brief {
    public var heading: String { title.isEmpty ? NoticeText.coverBody : title }
    public var asker: String { NoticeText.subtitle(agent: agent, place: place, hostName: hostName) }
}

extension ClosedReason {
    /// How the question ended.
    public var words: String { NoticeText.ended(self) }
    /// The same for what was on this card.
    public func words(about card: Card?) -> String { card?.isHostNotice == true ? HostNotice.over : words }
}

/// How long ago something was, in the few characters a list has room for.
public enum Age {
    public static func words(_ ms: UInt64) -> String {
        let minutes = ms / 60_000
        return switch minutes {
        case 0: "たった今"
        case ..<60: "\(minutes)分前"
        case ..<1_440: "\(minutes / 60)時間前"
        default: "\(minutes / 1_440)日前"
        }
    }

    /// A length of time, exact enough to tell a fast push from a slow one.
    public static func length(_ ms: UInt64) -> String {
        let tenths = ms / 100
        return tenths < 600 ? "\(tenths / 10).\(tenths % 10)秒" : "\(tenths / 600)分\(tenths % 600 / 10)秒"
    }
}

/// Why the list may not be the whole truth. Only the most important reason.
public enum FeedNotice: Hashable, Sendable {
    /// The hub does not know this device any more.
    case notPaired
    /// Nothing answers. The list is as old as `ageMs` says.
    case offline(ageMs: UInt64?)
    case connecting(ageMs: UInt64?)
    /// Questions this device could not check and therefore does not show.
    case refused(Int)
    /// Questions the hub has announced and this device has not loaded.
    case missing
    /// More waits than one state can hold. What is missing loads when it is opened.
    case tooMany

    public init?(_ inbox: QuestionInbox, status: HubFeed.Status, hubNowMs: UInt64) {
        let age = inbox.ageMs(hubNowMs: hubNowMs)
        switch status {
        case .notPaired: self = .notPaired
        case .offline: self = .offline(ageMs: age)
        case .connecting: self = .connecting(ageMs: age)
        case .online where inbox.refusedCards > 0: self = .refused(inbox.refusedCards)
        case .online where inbox.isCut: self = .tooMany
        case .online where inbox.missesSome: self = .missing
        case .online: return nil
        }
    }
}

/// What it means that the list has no open question. It must not say that nobody
/// waits when somebody does, or when nobody can tell.
public enum EmptyList: Hashable, Sendable {
    case loading
    /// Nothing was ever loaded, and the hub cannot be asked.
    case unknown
    /// Agents wait, but not with a question that has reached the devices.
    case atTerminal
    /// There are questions this device cannot show.
    case hidden
    case nobodyWaits
    /// Nobody waited when the hub was heard last.
    case nobodyWaited

    /// `nil` when there are open questions. `isSlow` says that connecting takes
    /// longer than usual.
    public init?(_ inbox: QuestionInbox, status: HubFeed.Status, isSlow: Bool) {
        guard inbox.open.isEmpty else { return nil }
        if inbox.stateMs == nil {
            self = status == .offline ? .unknown : .loading
        } else if inbox.counts.waiting > 0 {
            self = .atTerminal
        } else if inbox.refusedCards > 0 || inbox.missesSome {
            self = .hidden
        } else {
            self = status == .online || (status == .connecting && !isSlow) ? .nobodyWaits : .nobodyWaited
        }
    }
}

extension FleetHost {
    /// Its agents, first those that need a person, and among equals the one that
    /// has waited longest.
    public var ranked: [Agent] {
        agents.sorted { ($0.state.rank, $0.sinceMs, $0.id) < ($1.state.rank, $1.sinceMs, $1.id) }
    }
}

extension AgentState {
    fileprivate var rank: Int {
        switch self {
        case .waiting: 0
        case .finished: 1
        case .working: 2
        case .idle: 3
        case .unknown: 4
        }
    }
}

extension Agent {
    /// It waits for a person, but nothing it asks has reached the devices. Only its
    /// terminal shows what it wants.
    public var waitsAtTerminal: Bool { state == .waiting && questions.isEmpty }
}

extension Offers {
    /// The choices alone, in the order of the buttons.
    public var choices: [CardChoice] {
        buttons.compactMap { if case let .choice(choice) = $0 { choice } else { nil } }
    }

    /// What the person's own words must prove; `nil` when none are taken.
    public var wordsNeed: TrustLevel? {
        buttons.lazy.compactMap { if case let .reply(need) = $0 { need } else { nil } }.first
    }
}

extension Card {
    /// Whether allowing this is dangerous, by the need the host gave it.
    public var isGrave: Bool { choices.contains { $0.effect == .allow && $0.need == .presence } }
}

extension AnswerForm {
    /// The person's own words, for a page with one field for them: the reply when
    /// the card takes one, otherwise the text of its only part.
    public var words: String {
        get { card.reply != .none ? reply : text(of: 0) }
        set { if card.reply != .none { reply = newValue } else { write(newValue, in: 0) } }
    }

    /// These words as the whole answer.
    public var inWords: Result<AnswerContent, AnswerForm.Problem> {
        ReplyText.prepare(words).mapError { .text(part: nil, $0) }.flatMap { text in
            card.answer(inWords: text).map(Result.success) ?? .failure(.unanswered(part: 0))
        }
    }
}
